use std::ffi::{c_char, c_int, c_void};
use std::ptr::null_mut;

type Handle = *mut c_void;

#[link(name = "gtk-4")]
extern "C" {
    fn gtk_init_check() -> c_int;
    fn gtk_window_new() -> Handle;
    fn gtk_window_set_decorated(window: Handle, setting: c_int);
    fn gtk_window_fullscreen(window: Handle);
    fn gtk_window_present(window: Handle);
    fn gtk_widget_get_mapped(widget: Handle) -> c_int;
    fn gtk_widget_set_cursor_from_name(widget: Handle, name: *const c_char);
    fn gtk_widget_get_display(widget: Handle) -> Handle;
    fn gtk_css_provider_new() -> Handle;
    fn gtk_css_provider_load_from_data(provider: Handle, data: *const c_char, len: isize);
    fn gtk_style_context_add_provider_for_display(display: Handle, provider: Handle, priority: u32);
}

#[link(name = "glib-2.0")]
extern "C" {
    fn g_main_context_iteration(context: Handle, block: c_int) -> c_int;
}

fn main() {
    unsafe {
        if gtk_init_check() == 0 {
            std::process::exit(1);
        }
        let win = gtk_window_new();
        let provider = gtk_css_provider_new();
        let css = b"window { background: black; }";
        gtk_css_provider_load_from_data(provider, css.as_ptr().cast(), css.len() as isize);
        gtk_style_context_add_provider_for_display(gtk_widget_get_display(win), provider, 800);
        gtk_window_set_decorated(win, 0);
        gtk_window_fullscreen(win);
        gtk_widget_set_cursor_from_name(win, c"none".as_ptr());
        gtk_window_present(win);
        let mut ready = false;
        loop {
            g_main_context_iteration(null_mut(), 1);
            if !ready && gtk_widget_get_mapped(win) != 0 {
                println!("READY");
                ready = true;
            }
        }
    }
}
