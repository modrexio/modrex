//! The EGL and OpenGL calls the page surface needs, from the loader library GTK 3 already uses.

use std::ffi::{c_char, c_int, c_uint, c_void};

pub type EglDisplay = *mut c_void;
pub type EglSurface = *mut c_void;
pub type EglContext = *mut c_void;
pub type EglConfig = *mut c_void;

pub const EGL_NONE: c_int = 0x3038;
pub const EGL_CONFIG_ID: c_int = 0x3028;

pub const GL_BACK: c_uint = 0x0405;
pub const GL_FRAGMENT_SHADER: c_uint = 0x8B30;
pub const GL_LINEAR: c_int = 0x2601;
pub const GL_LINK_STATUS: c_uint = 0x8B82;
pub const GL_TEXTURE: c_int = 0x1702;
pub const GL_TEXTURE_2D: c_uint = 0x0DE1;
pub const GL_TEXTURE_MIN_FILTER: c_uint = 0x2801;
pub const GL_TRIANGLE_STRIP: c_uint = 0x0005;
pub const GL_VERTEX_SHADER: c_uint = 0x8B31;

/// The library exports each function as a variable that holds a pointer to it. The pointer
/// changes on the first call, once the library has found the driver's version.
macro_rules! load {
    ($($symbol:ident => $name:ident($($arg:ident: $type:ty),*) $(-> $result:ty)?;)*) => {
        #[link(name = "epoxy")]
        unsafe extern "C" {
            $(static mut $symbol: unsafe extern "C" fn($($type),*) $(-> $result)?;)*
            pub fn epoxy_gl_version() -> c_int;
        }
        $(
            pub unsafe fn $name($($arg: $type),*) $(-> $result)? {
                // SAFETY: the caller upholds what EGL or OpenGL asks for. Only the GTK thread
                // gets here, so nothing else reads the pointer while it changes.
                unsafe { $symbol($($arg),*) }
            }
        )*
    };
}

load! {
    epoxy_eglChooseConfig => egl_choose_config(display: EglDisplay, wanted: *const c_int, configs: *mut EglConfig, size: c_int, found: *mut c_int) -> c_uint;
    epoxy_eglCreateWindowSurface => egl_create_window_surface(display: EglDisplay, config: EglConfig, window: *mut c_void, attributes: *const c_int) -> EglSurface;
    epoxy_eglDestroySurface => egl_destroy_surface(display: EglDisplay, surface: EglSurface) -> c_uint;
    epoxy_eglGetCurrentContext => egl_get_current_context() -> EglContext;
    epoxy_eglGetCurrentDisplay => egl_get_current_display() -> EglDisplay;
    epoxy_eglGetError => egl_get_error() -> c_int;
    epoxy_eglMakeCurrent => egl_make_current(display: EglDisplay, draw: EglSurface, read: EglSurface, context: EglContext) -> c_uint;
    epoxy_eglQueryContext => egl_query_context(display: EglDisplay, context: EglContext, attribute: c_int, value: *mut c_int) -> c_uint;
    epoxy_eglSwapBuffers => egl_swap_buffers(display: EglDisplay, surface: EglSurface) -> c_uint;
    epoxy_eglSwapInterval => egl_swap_interval(display: EglDisplay, interval: c_int) -> c_uint;
    epoxy_glAttachShader => gl_attach_shader(program: c_uint, shader: c_uint);
    epoxy_glBindTexture => gl_bind_texture(target: c_uint, texture: c_uint);
    epoxy_glBindVertexArray => gl_bind_vertex_array(array: c_uint);
    epoxy_glCompileShader => gl_compile_shader(shader: c_uint);
    epoxy_glCreateProgram => gl_create_program() -> c_uint;
    epoxy_glCreateShader => gl_create_shader(kind: c_uint) -> c_uint;
    epoxy_glDrawArrays => gl_draw_arrays(mode: c_uint, first: c_int, count: c_int);
    epoxy_glDrawBuffer => gl_draw_buffer(buffer: c_uint);
    epoxy_glDrawBuffers => gl_draw_buffers(count: c_int, buffers: *const c_uint);
    epoxy_glGenVertexArrays => gl_gen_vertex_arrays(count: c_int, arrays: *mut c_uint);
    epoxy_glGetError => gl_get_error() -> c_uint;
    epoxy_glGetProgramiv => gl_get_program_iv(program: c_uint, name: c_uint, value: *mut c_int);
    epoxy_glGetUniformLocation => gl_get_uniform_location(program: c_uint, name: *const c_char) -> c_int;
    epoxy_glLinkProgram => gl_link_program(program: c_uint);
    epoxy_glShaderSource => gl_shader_source(shader: c_uint, count: c_int, sources: *const *const c_char, lengths: *const c_int);
    epoxy_glTexParameteri => gl_tex_parameter_i(target: c_uint, name: c_uint, value: c_int);
    epoxy_glUniform2f => gl_uniform_2f(location: c_int, x: f32, y: f32);
    epoxy_glUniform3f => gl_uniform_3f(location: c_int, x: f32, y: f32, z: f32);
    epoxy_glUseProgram => gl_use_program(program: c_uint);
    epoxy_glViewport => gl_viewport(x: c_int, y: c_int, width: c_int, height: c_int);
}
