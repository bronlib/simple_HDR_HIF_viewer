extern crate self as simple_HDR_HIF_viewer;


pub mod image_transforms;




#[cfg(target_os = "android")]
#[path = "main.rs"]
mod android_viewer;

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub fn android_main(app: winit::platform::android::activity::AndroidApp) {
    // The picker needs the current NativeActivity, including after recreation.
    unsafe { robius_android_env::set_activity_ptr(app.activity_as_ptr()) };
    android_viewer::run_android(app);
}