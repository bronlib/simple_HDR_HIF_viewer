extern crate self as simple_HDR_HIF_viewer;


pub mod image_transforms;




#[cfg(target_os = "android")]
#[path = "main.rs"]
mod android_viewer;

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub fn android_main(app: winit::platform::android::activity::AndroidApp) {
    android_viewer::run_android(app);
}