use gtk::{cairo, prelude::*};
use tauri::Manager;

/// Gives every window the rounded corners, shadow and resize edges GTK draws for native apps,
/// while the page keeps drawing the title bar. Call before any window is shown, because adding
/// a title bar to a window that is already on screen makes GTK tear it down and warn.
pub fn install(app: &tauri::App) -> tauri::Result<()> {
    let css = gtk::CssProvider::new();
    css.load_from_data(include_bytes!("linux_frame.css"))
        .expect("parse the bundled frame stylesheet");
    let screen = gtk::gdk::Screen::default().expect("GTK opens a display before setup runs");
    gtk::StyleContext::add_provider_for_screen(
        &screen,
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    for config in &app.config().app.windows {
        let window = app
            .get_webview_window(&config.label)
            .expect("Tauri creates the configured windows before setup");
        let content = window.default_vbox()?;
        // GTK counts the shadow toward a window's minimum size, so the configured minimum
        // has to sit on the content instead or the window shrinks below it.
        if let (Some(width), Some(height)) = (config.min_width, config.min_height) {
            content.set_size_request(width as i32, height as i32);
        }

        let window = window.gtk_window()?;
        let (x, y) = window.position();
        window.style_context().add_class("modrex-frame");
        // GTK draws its frame only around a window that has a title bar widget. An event box
        // has no height of its own. Tao already adds one on Wayland.
        if window.titlebar().is_none() {
            window.set_titlebar(Some(&gtk::EventBox::new()));
        }
        window.set_decorated(true);
        // Tao centered the window before it had a shadow. Moving it again lets GTK account
        // for the shadow, which X11 includes in the window's position.
        window.move_(x, y);

        // GTK picks between csd and solid-csd only once. When an X11 compositor stops later,
        // as KWin does for fullscreen games, the shadow would turn into a solid black band.
        let framed = window.downgrade();
        screen.connect_composited_changed(move |screen| {
            let Some(window) = framed.upgrade() else {
                return;
            };
            let style = window.style_context();
            if screen.is_composited() && style.has_class("csd") {
                style.remove_class("solid-csd");
                return;
            }
            style.add_class("solid-csd");
        });

        content.connect_draw(|content, cr| {
            let window = content.toplevel().expect("the content sits in a window");
            clip_corners(cr, content, corner_radius(&window));
            for child in content.children() {
                content.propagate_draw(&child, cr);
            }
            gtk::glib::Propagation::Stop
        });
    }
    Ok(())
}

/// The radius GTK uses right now, which is 0 while the window is tiled or maximized.
pub fn corner_radius(window: &gtk::Widget) -> i32 {
    let style = window.style_context();
    style
        .style_property_for_state("border-radius", style.state())
        .get()
        .expect("GTK reports border-radius as an integer")
}

/// GTK does not clip the page to the window's rounded corners. The clip is built from whole
/// pixel rectangles because GDK copies the page straight from the GPU only through those, and
/// any curve makes it read every frame back through the CPU. The smooth edge is the window
/// background, which GTK draws underneath.
fn clip_corners(cr: &cairo::Context, content: &gtk::Box, radius: i32) {
    let (width, height) = (content.allocated_width(), content.allocated_height());
    for row in 0..radius {
        let inset = corner_inset(radius, row);
        for y in [row, height - 1 - row] {
            cr.rectangle(inset.into(), y.into(), (width - 2 * inset).into(), 1.0);
        }
    }
    cr.rectangle(
        0.0,
        radius.into(),
        width.into(),
        (height - 2 * radius).into(),
    );
    cr.clip();
}

/// How many pixels of a row, counted from the top of a rounded corner, the curve cuts into.
fn corner_inset(radius: i32, row: i32) -> i32 {
    let (radius, rise) = (f64::from(radius), f64::from(radius - row));
    (radius - (radius * radius - rise * rise).sqrt()).ceil() as i32
}

#[cfg(test)]
mod tests {
    use super::corner_inset;

    #[test]
    fn frame_background_matches_the_page() {
        let page = include_str!("../../src/renderer/src/index.css");
        let (_, rest) = page.split_once("--modrex-surface: ").unwrap();
        let (surface, _) = rest.split_once(';').unwrap();
        let rule = format!(".modrex-frame {{\n    background-color: {surface};");
        assert!(include_str!("linux_frame.css").contains(&rule));
    }

    #[test]
    fn corner_pixels_stay_inside_the_curve() {
        let radius = 15;
        for row in 0..radius {
            let inset = corner_inset(radius, row);
            let from_center = |x: i32| f64::from(radius - x).hypot(f64::from(radius - row));
            assert!(from_center(inset) <= f64::from(radius));
            assert!(from_center(inset - 1) > f64::from(radius));
        }
    }
}
