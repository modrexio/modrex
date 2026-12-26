//! Puts the page on a Wayland surface of its own, above the one GTK draws.
//!
//! GTK 3 fills a buffer the size of the window in main memory for every frame, always at a whole
//! number scale, and paints GPU frames on a 60 Hz timer. That holds a maximized window near
//! 55 fps. Here WebKit hands its texture to the replaced gdk_cairo_draw_from_gl below, which
//! copies it on the GPU at the exact resolution of the screen, whenever the compositor asks.
//!
//! The web view stays in place and still gets all input. Whenever WebKit shows something this
//! surface would cover, or stops sending textures, GTK takes over again.

mod epoxy;

use std::{
    cell::{Cell, OnceCell, RefCell},
    error::Error,
    ffi::{CString, c_int, c_uint},
    mem, ptr,
    sync::LazyLock,
};

use gtk::{cairo, gdk, glib::ffi as glib, prelude::*};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle,
    backend::{Backend, ObjectId},
    delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_callback::{self, WlCallback},
        wl_compositor::WlCompositor,
        wl_region::WlRegion,
        wl_registry::{self, WlRegistry},
        wl_subcompositor::WlSubcompositor,
        wl_subsurface::WlSubsurface,
        wl_surface::WlSurface,
    },
};
use wayland_egl::WlEglSurface;
use wayland_protocols::wp::{
    fractional_scale::v1::client::{
        wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
        wp_fractional_scale_v1::{self, WpFractionalScaleV1},
    },
    viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
};

use crate::linux_frame;
use epoxy::*;

/// The compositor counts scale in steps of 1/120.
const SCALE_STEPS: u32 = 120;

/// Draws the visible part of WebKit's texture over the whole surface.
const VERTEX_SHADER: &str = "
uniform vec2 part;
out vec2 spot;
void main() {
    vec2 corner = vec2(gl_VertexID & 1, gl_VertexID >> 1);
    spot = vec2(corner.x * part.x, 1.0 - (1.0 - corner.y) * part.y);
    gl_Position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
}";

/// Leaves the window's rounded corners transparent, so the edge GTK draws shows through. The
/// parts of area are the width, the height and the corner radius, all in pixels.
const FRAGMENT_SHADER: &str = "
uniform sampler2D page;
uniform vec3 area;
in vec2 spot;
out vec4 color;
void main() {
    vec2 edge = min(gl_FragCoord.xy, area.xy - gl_FragCoord.xy);
    float reach = length(max(area.z - edge, 0.0));
    float inside = clamp(max(area.z, 0.5) + 0.5 - reach, 0.0, 1.0);
    color = vec4(texture(page, spot).rgb, 1.0) * inside;
}";

/// Ahead of GTK's own drawing at 120 and behind input at 0.
const PRIORITY: c_int = 110;

thread_local! {
    /// GDK and GLib call back into this file without any data to find the page by. Everything
    /// here runs on the GTK thread.
    static PAGE: OnceCell<Page> = const { OnceCell::new() };
}

/// Call before the window is shown, and only on Wayland. Fails on compositors that offer no
/// fractional scaling, where GTK keeps drawing the page.
pub fn install(view: gtk::Container) -> Result<(), Box<dyn Error>> {
    let page = Page::new(view)?;
    let window = page.view.toplevel().expect("the page sits in a window");
    // Hiding destroys the GTK surface that this one is attached to.
    window.connect_unmap(|_| with_page(Page::lower));
    PAGE.with(|slot| assert!(slot.set(page).is_ok(), "only one page is installed"));
    watch_events();
    Ok(())
}

fn with_page<T: Default>(f: impl FnOnce(&Page) -> T) -> T {
    PAGE.with(|page| page.get().map(f)).unwrap_or_default()
}

struct Page {
    view: gtk::Container,
    globals: Globals,
    queue: RefCell<EventQueue<Pacing>>,
    pacing: RefCell<Pacing>,
    plane: RefCell<Option<Plane>>,
    /// Set while this file, and not GTK, asks WebKit to draw.
    drawing: Cell<bool>,
    presented: Cell<bool>,
    unusable: Cell<bool>,
    /// WebKit only draws into a cairo context, so it gets one nobody looks at.
    scratch: cairo::Context,
}

struct Globals {
    connection: Connection,
    handle: QueueHandle<Pacing>,
    compositor: WlCompositor,
    subcompositor: WlSubcompositor,
    viewporter: WpViewporter,
    scales: WpFractionalScaleManagerV1,
}

#[derive(Default)]
struct Pacing {
    /// A frame is on its way to the screen and the compositor has not asked for the next one.
    busy: bool,
    /// WebKit has something newer than what is on screen.
    stale: bool,
    scale: Option<u32>,
}

/// A frame from WebKit, stored bottom row first.
struct Frame {
    texture: c_uint,
    width: i32,
    height: i32,
    scale: i32,
}

/// Position and size are in GTK's units, relative to the window including its shadow.
#[derive(Clone, Copy, PartialEq)]
struct Layout {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    radius: i32,
}

impl Page {
    fn new(view: gtk::Container) -> Result<Self, Box<dyn Error>> {
        let display = view.display();
        // SAFETY: the caller checked that this is a Wayland display, and GTK keeps it open until
        // the process ends.
        let backend = unsafe {
            Backend::from_foreign_display(
                gdk_wayland_sys::gdk_wayland_display_get_wl_display(display.as_ptr().cast()).cast(),
            )
        };
        let connection = Connection::from_backend(backend);
        let (globals, queue) = registry_queue_init::<Pacing>(&connection)?;
        let handle = queue.handle();
        let globals = Globals {
            compositor: globals.bind(&handle, 4..=4, ())?,
            subcompositor: globals.bind(&handle, 1..=1, ())?,
            viewporter: globals.bind(&handle, 1..=1, ())?,
            scales: globals.bind(&handle, 1..=1, ())?,
            connection,
            handle,
        };
        let scratch = cairo::ImageSurface::create(cairo::Format::ARgb32, 1, 1)?;
        Ok(Self {
            view,
            globals,
            queue: RefCell::new(queue),
            pacing: RefCell::default(),
            plane: RefCell::default(),
            drawing: Cell::default(),
            presented: Cell::default(),
            unusable: Cell::default(),
            scratch: cairo::Context::new(&scratch)?,
        })
    }

    /// Returns whether the frame needs no drawing by GTK.
    fn receive(&self, frame: &Frame) -> bool {
        if self.drawing.get() {
            self.present(frame);
            return true;
        }
        self.mark_stale();
        if self.plane.borrow().is_some() {
            return true;
        }
        // GTK still draws this frame, so the window is never empty while the surface appears.
        self.raise();
        false
    }

    fn mark_stale(&self) {
        self.pacing.borrow_mut().stale = true;
    }

    fn raise(&self) {
        if self.unusable.get() || self.has_overlay() {
            return;
        }
        let window = self.view.window().expect("a drawn page has a window");
        match Plane::new(&window, &self.globals) {
            Ok(plane) => {
                self.plane.replace(Some(plane));
                // SAFETY: the handler has the signature GDK expects and lives forever.
                unsafe {
                    gdk::ffi::gdk_window_set_invalidate_handler(window.as_ptr(), Some(invalidated));
                }
            }
            Err(error) => self.give_up(&*error),
        }
    }

    fn give_up(&self, error: &dyn std::fmt::Display) {
        log::warn!("The page cannot have its own surface, so GTK draws it: {error}");
        self.unusable.set(true);
    }

    /// Hands the page back to GTK.
    fn lower(&self) {
        if self.plane.take().is_none() {
            return;
        }
        self.pacing.borrow_mut().busy = false;
        if let Some(window) = self.view.window() {
            // SAFETY: clears the handler set in raise.
            unsafe { gdk::ffi::gdk_window_set_invalidate_handler(window.as_ptr(), None) };
        }
        self.view.queue_draw();
    }

    /// Script dialogs and the docked inspector are GTK widgets inside the web view, so the
    /// surface would hide them.
    fn has_overlay(&self) -> bool {
        let mut overlay = false;
        self.view.forall(|child| overlay |= child.is_visible());
        overlay
    }

    fn wants_drawing(&self) -> bool {
        let mut pacing = self.pacing.borrow_mut();
        if let Err(error) = self.queue.borrow_mut().dispatch_pending(&mut pacing) {
            log::error!("Lost the Wayland connection: {error}");
            return false;
        }
        pacing.stale && !pacing.busy && self.plane.borrow().is_some()
    }

    fn draw(&self) {
        self.pacing.borrow_mut().stale = false;
        self.presented.set(false);
        if !self.has_overlay() {
            self.drawing.set(true);
            self.view.draw(&self.scratch);
            self.drawing.set(false);
        }
        if !self.presented.get() {
            self.lower();
        }
    }

    fn present(&self, frame: &Frame) {
        let plane = self.plane.borrow();
        let plane = plane.as_ref().expect("drawing only starts with a surface");
        let window = self.view.toplevel().expect("the page sits in a window");
        let scale = self
            .pacing
            .borrow()
            .scale
            .unwrap_or(frame.scale as u32 * SCALE_STEPS);
        let layout = self.layout(&window, frame);
        if plane.arrange(layout, &self.globals) {
            // The position takes effect with the next commit of the GTK surface.
            window.queue_draw();
        }
        plane.layer.surface.frame(&self.globals.handle, ());
        self.pacing.borrow_mut().busy = true;
        match plane.draw(frame, layout, scale) {
            Ok(()) => self.presented.set(true),
            Err(error) => self.give_up(&error),
        }
    }

    fn layout(&self, window: &gtk::Widget, frame: &Frame) -> Layout {
        let (x, y) = self
            .view
            .translate_coordinates(window, 0, 0)
            .expect("the page sits in the window");
        let content = self.view.parent().expect("the page sits in a box");
        let (margin, _) = self
            .view
            .translate_coordinates(&content, 0, 0)
            .expect("the page sits in the box");
        Layout {
            x,
            y,
            // While the window shrinks, WebKit's last frame is still larger than the window.
            width: self.view.allocated_width().min(frame.width / frame.scale),
            height: self.view.allocated_height().min(frame.height / frame.scale),
            radius: (linux_frame::corner_radius(window) - margin).max(0),
        }
    }
}

/// The protocol objects of the surface.
struct Layer {
    surface: WlSurface,
    subsurface: WlSubsurface,
    viewport: WpViewport,
    scale: WpFractionalScaleV1,
}

impl Layer {
    fn new(parent: &gdk::Window, globals: &Globals) -> Result<Self, Box<dyn Error>> {
        let handle = &globals.handle;
        // SAFETY: GDK owns the surface and keeps it while the window is on screen.
        let parent = unsafe {
            ObjectId::from_ptr(
                WlSurface::interface(),
                gdk_wayland_sys::gdk_wayland_window_get_wl_surface(parent.as_ptr().cast()).cast(),
            )
        }?;
        let parent = WlSurface::from_id(&globals.connection, parent)?;
        let surface = globals.compositor.create_surface(handle, ());
        let subsurface = globals
            .subcompositor
            .get_subsurface(&surface, &parent, handle, ());
        subsurface.set_desync();
        // An empty region sends all input to the GTK surface underneath.
        let nothing = globals.compositor.create_region(handle, ());
        surface.set_input_region(Some(&nothing));
        nothing.destroy();
        Ok(Self {
            viewport: globals.viewporter.get_viewport(&surface, handle, ()),
            scale: globals.scales.get_fractional_scale(&surface, handle, ()),
            surface,
            subsurface,
        })
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        self.scale.destroy();
        self.viewport.destroy();
        self.subsurface.destroy();
        self.surface.destroy();
    }
}

/// The surface together with what it takes to draw on it. Fields drop in order, and the EGL
/// window has to go before the Wayland surface.
struct Plane {
    context: gdk::GLContext,
    canvas: Canvas,
    drawn_before: Cell<bool>,
    window: WlEglSurface,
    layer: Layer,
    layout: Cell<Option<Layout>>,
}

struct Canvas {
    display: EglDisplay,
    surface: EglSurface,
    uniforms: Uniforms,
}

/// Where the shaders expect the values of the same name.
struct Uniforms {
    part: c_int,
    area: c_int,
}

impl Plane {
    fn new(view: &gdk::Window, globals: &Globals) -> Result<Self, Box<dyn Error>> {
        // Shares textures with every other context of the window, WebKit's included.
        let context = view.create_gl_context()?;
        context.realize()?;
        let layer = Layer::new(&view.toplevel(), globals)?;
        let window = WlEglSurface::new(layer.surface.id(), 1, 1)?;
        context.make_current();
        // SAFETY: the context is current, and the window outlives the surface made from it.
        let prepared = unsafe { prepare_drawing(&window, context.uses_es()) };
        gdk::GLContext::clear_current();
        Ok(Self {
            context,
            canvas: prepared?,
            drawn_before: Cell::new(false),
            window,
            layer,
            layout: Cell::new(None),
        })
    }

    /// Returns whether the surface moved.
    fn arrange(&self, layout: Layout, globals: &Globals) -> bool {
        let previous = self.layout.replace(Some(layout));
        if previous == Some(layout) {
            return false;
        }
        let Layout {
            x,
            y,
            width,
            height,
            radius,
        } = layout;
        self.layer.viewport.set_destination(width, height);
        let opaque = globals.compositor.create_region(&globals.handle, ());
        opaque.add(radius, 0, width - 2 * radius, height);
        opaque.add(0, radius, width, height - 2 * radius);
        self.layer.surface.set_opaque_region(Some(&opaque));
        opaque.destroy();
        self.layer.subsurface.set_position(x, y);
        previous.is_none_or(|previous| (previous.x, previous.y) != (x, y))
    }

    fn draw(&self, frame: &Frame, layout: Layout, scale: u32) -> Result<(), String> {
        let (width, height) = (
            to_pixels(layout.width, scale),
            to_pixels(layout.height, scale),
        );
        let canvas = &self.canvas;
        self.window.resize(width, height, 0, 0);
        self.context.make_current();
        // SAFETY: the context is current, and it shares the texture with WebKit's context.
        let drawn = unsafe {
            let context = egl_get_current_context();
            if egl_make_current(canvas.display, canvas.surface, canvas.surface, context) == 0 {
                Err(format!("EGL error {:#x}", egl_get_error()))
            } else {
                let radius = to_pixels(layout.radius, scale);
                self.paint(frame, layout, (width, height, radius))
            }
        };
        // GDK remembers which context it made current and would trust that memory otherwise.
        gdk::GLContext::clear_current();
        drawn
    }

    /// # Safety
    ///
    /// The context has to be current on the surface.
    unsafe fn paint(
        &self,
        frame: &Frame,
        layout: Layout,
        (width, height, radius): (i32, i32, i32),
    ) -> Result<(), String> {
        let part = |length: i32, whole: i32| (length * frame.scale) as f32 / whole as f32;
        let Canvas {
            display,
            surface,
            ref uniforms,
        } = self.canvas;
        // SAFETY: upheld by the caller.
        unsafe {
            gl_viewport(0, 0, width, height);
            gl_bind_texture(GL_TEXTURE_2D, frame.texture);
            // WebKit asks for the nearest pixel, which looks jagged at a fractional scale.
            gl_tex_parameter_i(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
            gl_uniform_2f(
                uniforms.part,
                part(layout.width, frame.width),
                part(layout.height, frame.height),
            );
            gl_uniform_3f(uniforms.area, width as f32, height as f32, radius as f32);
            gl_draw_arrays(GL_TRIANGLE_STRIP, 0, 4);
            gl_bind_texture(GL_TEXTURE_2D, 0);
            // A driver that refuses WebKit's texture already refuses the first one. Asking after
            // every frame would make the app wait for the driver.
            if !self.drawn_before.replace(true) {
                let error = gl_get_error();
                if error != 0 {
                    return Err(format!("OpenGL error {error:#x}"));
                }
            }
            if egl_swap_buffers(display, surface) == 0 {
                return Err(format!("EGL error {:#x}", egl_get_error()));
            }
        }
        Ok(())
    }
}

impl Drop for Plane {
    fn drop(&mut self) {
        // SAFETY: nothing is current on the surface, because draw always releases it. The
        // program goes away with the context.
        unsafe { egl_destroy_surface(self.canvas.display, self.canvas.surface) };
    }
}

/// Makes an EGL surface for the window and leaves the context ready to draw on it.
///
/// # Safety
///
/// A GDK context has to be current, and the window has to outlive the surface.
unsafe fn prepare_drawing(window: &WlEglSurface, uses_es: bool) -> Result<Canvas, Box<dyn Error>> {
    // SAFETY: the caller made a context current, and every pointer is to a local variable.
    unsafe {
        let needed = if uses_es { 30 } else { 32 };
        let version = epoxy_gl_version();
        if version < needed {
            return Err(format!("OpenGL version {version} is older than {needed}").into());
        }
        let uniforms = use_page_program(uses_es)?;
        let display = egl_get_current_display();
        let context = egl_get_current_context();
        let mut id = 0;
        egl_query_context(display, context, EGL_CONFIG_ID, &mut id);
        let (mut config, mut found) = (ptr::null_mut(), 0);
        egl_choose_config(
            display,
            [EGL_CONFIG_ID, id, EGL_NONE].as_ptr(),
            &mut config,
            1,
            &mut found,
        );
        let surface =
            egl_create_window_surface(display, config, window.ptr().cast_mut().cast(), ptr::null());
        if surface.is_null() {
            return Err(format!("EGL error {:#x}", egl_get_error()).into());
        }
        if egl_make_current(display, surface, surface, context) == 0 {
            let error = egl_get_error();
            egl_destroy_surface(display, surface);
            return Err(format!("EGL error {error:#x}").into());
        }
        // GDK makes a new context current without a surface, and OpenGL then starts with drawing
        // switched off. Mesa switches it on by itself, but NVIDIA shows a black page.
        if uses_es {
            gl_draw_buffers(1, &GL_BACK);
        } else {
            gl_draw_buffer(GL_BACK);
        }
        // The frame callback already sets the pace. Waiting here too would block the app.
        egl_swap_interval(display, 0);
        Ok(Canvas {
            display,
            surface,
            uniforms,
        })
    }
}

/// Compiles the shaders. The program stays in use, because nothing else draws with this context.
///
/// # Safety
///
/// The context to draw with has to be current.
unsafe fn use_page_program(uses_es: bool) -> Result<Uniforms, Box<dyn Error>> {
    let version = if uses_es {
        "#version 300 es\nprecision highp float;"
    } else {
        "#version 150"
    };
    // SAFETY: upheld by the caller, and every pointer is to a local variable.
    unsafe {
        let program = gl_create_program();
        for (kind, source) in [
            (GL_VERTEX_SHADER, VERTEX_SHADER),
            (GL_FRAGMENT_SHADER, FRAGMENT_SHADER),
        ] {
            let source = CString::new(format!("{version}{source}"))?;
            let shader = gl_create_shader(kind);
            gl_shader_source(shader, 1, &source.as_ptr(), ptr::null());
            gl_compile_shader(shader);
            gl_attach_shader(program, shader);
        }
        gl_link_program(program);
        let mut linked = 0;
        gl_get_program_iv(program, GL_LINK_STATUS, &mut linked);
        if linked == 0 {
            return Err("the driver rejected the shaders".into());
        }
        gl_use_program(program);
        // Core contexts draw nothing without a vertex array, even an empty one.
        let mut vertices = 0;
        gl_gen_vertex_arrays(1, &mut vertices);
        gl_bind_vertex_array(vertices);
        Ok(Uniforms {
            part: gl_get_uniform_location(program, c"part".as_ptr()),
            area: gl_get_uniform_location(program, c"area".as_ptr()),
        })
    }
}

/// The compositor expects halves to round up.
fn to_pixels(length: i32, scale: u32) -> i32 {
    (length * scale as i32 + SCALE_STEPS as i32 / 2) / SCALE_STEPS as i32
}

impl Dispatch<WlCallback, ()> for Pacing {
    fn event(
        pacing: &mut Self,
        _: &WlCallback,
        _: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        pacing.busy = false;
    }
}

impl Dispatch<WpFractionalScaleV1, ()> for Pacing {
    fn event(
        pacing: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            pacing.scale = Some(scale);
            pacing.stale = true;
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Pacing {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Pacing: WlCompositor);
delegate_noop!(Pacing: WlRegion);
delegate_noop!(Pacing: WlSubcompositor);
delegate_noop!(Pacing: WlSubsurface);
delegate_noop!(Pacing: ignore WlSurface);
delegate_noop!(Pacing: WpFractionalScaleManagerV1);
delegate_noop!(Pacing: WpViewport);
delegate_noop!(Pacing: WpViewporter);

/// GDK reads the Wayland socket for everyone, but it does not say when it has put something in
/// another queue. GLib asks every source before each wait, so that is where the queue is checked.
fn watch_events() {
    let functions = Box::leak(Box::new(glib::GSourceFuncs {
        prepare: Some(prepare),
        check: None,
        dispatch: Some(dispatch),
        finalize: None,
        closure_callback: None,
        closure_marshal: None,
    }));
    // SAFETY: the functions live forever, and the source has no data beyond the GSource itself.
    unsafe {
        let source = glib::g_source_new(functions, mem::size_of::<glib::GSource>() as u32);
        glib::g_source_set_priority(source, PRIORITY);
        glib::g_source_attach(source, ptr::null_mut());
        glib::g_source_unref(source);
    }
}

unsafe extern "C" fn prepare(_: *mut glib::GSource, timeout: *mut c_int) -> glib::gboolean {
    // SAFETY: GLib passes a valid place for the timeout. No timeout is needed.
    unsafe { *timeout = -1 };
    with_page(Page::wants_drawing).into()
}

unsafe extern "C" fn dispatch(
    _: *mut glib::GSource,
    _: glib::GSourceFunc,
    _: glib::gpointer,
) -> glib::gboolean {
    with_page(Page::draw);
    glib::G_SOURCE_CONTINUE
}

/// WebKit announces a new frame by asking GTK to redraw the web view. Leaving nothing to redraw
/// keeps GTK out of it.
unsafe extern "C" fn invalidated(
    _: *mut gdk::ffi::GdkWindow,
    region: *mut cairo::ffi::cairo_region_t,
) {
    with_page(Page::mark_stale);
    // SAFETY: GDK passes a region it owns and expects the handler to change.
    unsafe { cairo::ffi::cairo_region_subtract(region, region) };
}

type DrawFromGl = unsafe extern "C" fn(
    *mut cairo::ffi::cairo_t,
    *mut gdk::ffi::GdkWindow,
    c_int,
    c_int,
    c_int,
    c_int,
    c_int,
    c_int,
    c_int,
);

/// Replaces the GDK function of the same name. The dynamic linker looks in the program before
/// its libraries, so WebKit calls this one, and it is the only place WebKit shows its texture.
#[unsafe(no_mangle)]
unsafe extern "C" fn gdk_cairo_draw_from_gl(
    cr: *mut cairo::ffi::cairo_t,
    window: *mut gdk::ffi::GdkWindow,
    source: c_int,
    source_type: c_int,
    scale: c_int,
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
) {
    static ORIGINAL: LazyLock<DrawFromGl> = LazyLock::new(|| {
        // SAFETY: GTK is loaded, so the next function of this name is GDK's, with this signature.
        unsafe {
            let original = libc::dlsym(libc::RTLD_NEXT, c"gdk_cairo_draw_from_gl".as_ptr());
            assert!(!original.is_null(), "GDK has no gdk_cairo_draw_from_gl");
            mem::transmute::<*mut libc::c_void, DrawFromGl>(original)
        }
    });

    let received = source_type == GL_TEXTURE
        && with_page(|page| {
            let shows_page = page.view.window().is_some_and(|own| own.as_ptr() == window);
            shows_page
                && page.receive(&Frame {
                    texture: source as c_uint,
                    width,
                    height,
                    scale,
                })
        });
    if !received {
        // SAFETY: passes on exactly what the caller gave.
        unsafe {
            ORIGINAL(cr, window, source, source_type, scale, x, y, width, height);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{gdk_cairo_draw_from_gl, to_pixels};

    #[test]
    fn libraries_find_the_replacement_first() {
        // SAFETY: only looks the name up.
        let found = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"gdk_cairo_draw_from_gl".as_ptr()) };
        assert_eq!(found, gdk_cairo_draw_from_gl as *mut libc::c_void);
    }

    #[test]
    fn pixel_sizes_match_what_the_compositor_expects() {
        assert_eq!(to_pixels(2048, 150), 2560);
        assert_eq!(to_pixels(1198, 150), 1498);
        assert_eq!(to_pixels(1083, 180), 1625);
        assert_eq!(to_pixels(800, 120), 800);
    }
}
