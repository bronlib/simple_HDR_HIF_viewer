<<<<<<< HEAD
#![doc = include_str!("../README.md")]
=======
extern crate self as simple_HDR_HIF_viewer;
>>>>>>> zoom

pub mod gpu;
pub mod image_transforms;

use egui::{Color32, RichText};

use eframe::CreationContext;
use eframe::epaint::tessellator::Path;

<<<<<<< HEAD
use eframe::egui;
use image::imageops::flip_horizontal_in_place;
use image::{DynamicImage, ImageBuffer, ImageReader, Rgba};

use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

//use eframe::egui::{CentralPanel, ComboBox, Popup, PopupCloseBehavior};

#[cfg(target_os = "android")]
jni::bind_java_type! {
    Activity => "android.app.Activity"
}

use robius_file_picker::{FileDialog, LocalFile};

use image_transforms::decode_hif::{RgbImageNits, create_decoded_hif};

pub fn eframe_native_options() -> eframe::NativeOptions {
    let mut options = eframe::NativeOptions::default();
    options.renderer = eframe::Renderer::Wgpu;
    options.wgpu_options.surface_format_selector = Arc::new(|caps| {
        let format = eframe::wgpu::TextureFormat::Rgba16Float;
        let color_space = eframe::wgpu::SurfaceColorSpace::ExtendedSrgbLinear;
        caps.color_spaces(format)
            .contains(eframe::wgpu::SurfaceColorSpaces::EXTENDED_SRGB_LINEAR)
            .then_some((format, color_space))
    });
    options
}

fn display_hdr_summary(info: &eframe::wgpu::DisplayHdrInfo) -> String {
    let depth = match info.bits_per_color {
        Some(bits) => format!("{bits} bits/color, {}-bit RGB", u16::from(bits) * 3),
        None => "pixel depth unknown".to_owned(),
    };
    format!(
        "{depth}; chromaticity: {:?}; luminance: {:?}",
        info.chromaticity, info.luminance
    )
}
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    // robius-file-picker needs the NativeActivity to launch its fragment.
    unsafe { robius_android_env::set_activity_ptr(app.activity_as_ptr()) };

    let app_for_ui = app.clone();

    let options = eframe::NativeOptions {
        android_app: Some(app),
        viewport: egui::ViewportBuilder::default().with_inner_size([620.0, 880.0]),
        ..eframe_native_options()
    };

    eframe::run_native(
        "My egui App",
        options,
        Box::new(move |cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);

            let mut my_app = MyApp::new(cc);
            my_app.android_app = Some(app_for_ui);
            Ok(Box::new(my_app))
        }),
    );
}

pub struct MyApp {
    picked_path: Option<LocalFile>,
    path_tx: Sender<LocalFile>,
    path_rx: Receiver<LocalFile>,
    spin: bool,
    image_popup_open: bool,
    image_texture: Option<egui::TextureHandle>,
    image_size: Option<egui::Vec2>,
    image_rx: Option<Receiver<RgbImageNits>>,
    loading: bool,
    gain_mapped_jpeg: Option<Vec<u8>>,
    create_gainmapped_jpg: bool,
    zoom: f32,
    image_offset: egui::Vec2,
    rotate: bool,
    hdr_viewer_status: Option<String>,
    wgpu_render_state: Option<eframe::egui_wgpu::RenderState>,
    hdr_renderer: Option<Arc<gpu::hdr_renderer::HdrImageRenderer>>,
    hdr_open: bool,
    rotated: Arc<AtomicBool>,

    #[cfg(target_os = "android")]
    android_app: Option<winit::platform::android::activity::AndroidApp>,
}

impl Default for MyApp {
    fn default() -> Self {
        let (path_tx, path_rx) = std::sync::mpsc::channel();

        Self {
            picked_path: None,
            path_tx,
            path_rx,
            spin: false,
            image_popup_open: false,
            image_texture: None,
            image_size: None,
            image_rx: None,
            loading: false,
            gain_mapped_jpeg: None,
            create_gainmapped_jpg: false,
            zoom: 1.0,
            image_offset: egui::vec2(0.0, 0.0),
            rotate: false,
            hdr_viewer_status: None,
            wgpu_render_state: None,
            hdr_renderer: None,
            hdr_open: false,
            rotated: Arc::new(AtomicBool::new(false)),
            #[cfg(target_os = "android")]
            android_app: None,
        }
    }
}

impl MyApp {
    pub fn new(cc: &CreationContext) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let (path_tx, path_rx) = mpsc::channel();
        Self {
            spin: false,
            picked_path: None,
            path_tx,
            path_rx,
            image_popup_open: false,
            image_texture: None,
            image_size: Some(egui::vec2(0.0, 0.0)),
            image_rx: None,
            loading: false,
            gain_mapped_jpeg: None,
            create_gainmapped_jpg: false,
            zoom: 1.0,
            image_offset: egui::vec2(0.0, 0.0),
            rotate: false,
            hdr_viewer_status: None,
            wgpu_render_state: cc.wgpu_render_state.clone(),
            hdr_renderer: None,
            hdr_open: false,
            rotated: Arc::new(AtomicBool::new(false)),
            #[cfg(target_os = "android")]
            android_app: None,
        }
    }
}

impl eframe::App for MyApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.hdr_open && cfg!(target_os = "android") {
            self.show_hdr_screen(ui);
            return;
        }
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("hif2jpeg v0.3.0");
                ui.label("   ");
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                if ui
                    .add(egui::Button::new("X").fill(egui::Color32::RED))
                    .clicked()
                {
                    #[cfg(target_os = "android")]
                    if let Some(app) = self.android_app.clone() {
                        background_android_task(app);
                    }

                    #[cfg(not(target_os = "android"))]
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.horizontal(|ui| {
                ui.label("    ");
                ui.label("Select a HIF or heif  file to decode");
            });

            if ui.button("Open file…").clicked() && self.spin==false {
                self.spin = true;
                let tx = self.path_tx.clone();
                FileDialog::new()
                    .add_filter("HIF pictures", &["HIF", "heif", "heic"])
                    .pick_file(move |result| {
                        if let Ok(Some(file)) = result {
                            match file.into_local_file() {
                                Ok(local_file) => {
                                    let _ = tx.send(local_file);
                                }
                                Err(err) => eprintln!("Could not access selected file: {err}"),
                            }
                        }
                    })
                    .expect("failed to show file dialog");
            };
            while let Ok(file) = self.path_rx.try_recv() {
                self.picked_path = Some(file);
            }

            if let Some(selected_file) = self.picked_path.as_ref() {
                let path = selected_file.path();

                if path.is_file() {
                    ui.horizontal(|ui| {
                        ui.label("Picked file:");
                        ui.monospace(path.display().to_string());
                    });

                    /*
                    if self.hdr_renderer.is_some() && ui.button("Open HDR view").clicked() {
                        self.hdr_open = true;
                    }
                    */
                }

                if path.is_file() && !self.loading && self.spin {
                    // Keep the LocalFile (and any temporary copy it owns) alive
                    // while the decode thread uses its path.
                    println!("Going to decode hif");
                    let selected_file = selected_file.clone();
                    let path = selected_file.path().to_path_buf();
                    let (tx, rx) = mpsc::channel();
                    let create_file = self.create_gainmapped_jpg.clone();

                    std::thread::spawn(move || {
                        let _keep_file_alive = selected_file;
                        let choose_file = create_file;
                        let extension = path
                            .extension()
                            .and_then(|s| s.to_str())
                            .unwrap_or("")
                            .to_ascii_lowercase();

                        let struc_result = create_decoded_hif(&path).expect("cannot create hif");
                        let _ = tx.send(struc_result);
                    });

                    self.image_rx = Some(rx);
                    self.loading = true;
                }
            }

            if ui.button("rotate").clicked() {
                self.rotate = !self.rotate;
            }

            let decoded_image = self.image_rx.as_ref().and_then(|rx| rx.try_recv().ok());
            if let Some(rgb_nits) = decoded_image {
                self.hdr_open = true;
                self.loading = false;
                if let Some(render_state) = self.wgpu_render_state.as_ref() {
                    match gpu::hdr_renderer::HdrImageRenderer::new(
                        render_state,
                        &rgb_nits,
                        Arc::clone(&self.rotated),
                    ) {
                        Ok(renderer) => {
                            self.hdr_renderer = Some(Arc::new(renderer));
                            self.hdr_viewer_status = None;
                        }
                        Err(error) => self.hdr_viewer_status = Some(error),
                    }
                } else {
                    self.hdr_viewer_status = Some("eframe did not provide a wgpu renderer".into());
                }
            }
            if let Some(status) = &self.hdr_viewer_status {
                ui.label(status);
            }

            if self.spin {
                ui.spinner();
                ui.label("File Requested..");
            }else{
                ui.label("Waiting for a new file request");
            }

            if self.loading {
                ui.spinner();
                ui.label("Decoding picture…");
            }
        });

        if self.hdr_open && !cfg!(target_os = "android") {
            self.show_hdr_viewport(ui.ctx());
        }
    }
}

impl MyApp {
    fn show_hdr_screen(&mut self, ui: &mut egui::Ui) {
        self.spin = false;
        let Some(renderer) = self.hdr_renderer.as_ref().cloned() else {
            self.hdr_open = false;
            return;
        };
        let render_state = self.wgpu_render_state.clone();
        let rotated = Arc::clone(&self.rotated);
        let mut close = false;
        ui.horizontal(|ui| {
            if ui.small_button("X").clicked() {
                close = true;
            }
            if ui.small_button("Rotate").clicked() {
                let value = !rotated.load(Ordering::Relaxed);
                rotated.store(value, Ordering::Relaxed);
                renderer.set_rotated(value);
            }
            if let Some(state) = render_state.as_ref() {
                let info = state.display_hdr_info.read();
                ui.small(display_hdr_summary(&info));
            }
        });
        let rect = ui.available_rect_before_wrap();
        if let Some(state) = render_state.as_ref() {
            renderer.set_surface_aspect(&state.queue, rect.width() / rect.height().max(1.0));
        }
        ui.painter().add(renderer.paint_shape(rect));
        ui.allocate_rect(rect, egui::Sense::hover());
        if close {
            self.hdr_open = false;
        }
    }

    fn show_hdr_viewport(&mut self, ctx: &egui::Context) {
        if self.spin {
             println!("show hdr viewport");
        };
        self.spin = false;
        let renderer = self.hdr_renderer.clone();
        let render_state = self.wgpu_render_state.clone();
        let rotated = Arc::clone(&self.rotated);
        let viewport = egui::ViewportId::from_hash_of("hdr-surface-viewer");
        let builder = egui::ViewportBuilder::default()
            .with_title("HDR viewer")
            .with_fullscreen(true)
            .with_decorations(false);
        let mut close = false;
        ctx.show_viewport_immediate(viewport, builder, |viewport_ctx, _| {
            let Some(renderer) = renderer.as_ref() else {
                return;
            };
            viewport_ctx.horizontal(|ui| {
                if ui.small_button("X").clicked() {
                    close = true;
                }
                if ui.small_button("Rotate").clicked() {
                    let value = !rotated.load(Ordering::Relaxed);
                    rotated.store(value, Ordering::Relaxed);
                    renderer.set_rotated(value);
                }
                if let Some(state) = render_state.as_ref() {
                    let info = state.display_hdr_info.read();
                    ui.small(display_hdr_summary(&info));
                }
            });
            let rect = viewport_ctx.available_rect_before_wrap();
            if let Some(state) = render_state.as_ref() {
                renderer.set_surface_aspect(&state.queue, rect.width() / rect.height().max(1.0));
            }
            viewport_ctx.painter().add(renderer.paint_shape(rect));
            viewport_ctx.allocate_rect(rect, egui::Sense::hover());
            if viewport_ctx.input(|input| input.viewport().close_requested()) {
                close = true;
            }
        });
        if close {
            self.hdr_open = false;
        }
    }
}

#[cfg(target_os = "android")]
#[cfg(target_os = "android")]
fn background_android_task(app: winit::platform::android::activity::AndroidApp) {
    let callback_app = app.clone();

    app.run_on_java_main_thread(Box::new(move || {
        let vm = unsafe { jni::JavaVM::from_raw(callback_app.vm_as_ptr().cast()) };

        let activity_ptr = callback_app.activity_as_ptr() as jni::sys::jobject;

        let result = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
            // This is an AndroidApp-owned global reference.
            let activity =
                unsafe { env.as_cast_raw::<jni::refs::Global<Activity>>(&activity_ptr)? };

            env.call_method(
                activity.as_ref(),
                jni::jni_str!("moveTaskToBack"),
                jni::jni_sig!((non_root: jboolean) -> jboolean),
                &[jni::objects::JValue::Bool(true)],
            )?;

            Ok(())
        });

        if let Err(err) = result {
            eprintln!("Could not move app to background: {err}");
        }
    }));
}
=======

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
>>>>>>> zoom
