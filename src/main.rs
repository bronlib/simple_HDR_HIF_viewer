use simple_HDR_HIF_viewer::{MyApp, eframe_native_options};

fn main() -> eframe::Result {
    eframe::run_native(
        "Simple_HDR_HIF_viewer",
        eframe_native_options(),
        Box::new(|cc| Ok(Box::new(MyApp::new(cc)))),
    )
}
