use crate::config::{CRAWL_CONCURRENCY, MAX_FORM_FILE_BYTES, MAX_FORM_PDF_PAGES};
use crate::crawler::run_crawl_job;
use crate::db::Database;
use crate::models::{
    AllowedFileTypes, CrawlConfig, CrawlStats, CrawlerEvent, DocumentRecord, LogEntry, LogLevel,
    SourceCategoryFilter,
};
use chrono::Local;
use eframe::egui;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{self, UnboundedReceiver};

const SETTING_OUTPUT_DIR: &str = "output_dir";
const SETTING_ALLOWED_TYPES: &str = "allowed_types";
const SETTING_CRAWL_CONDITION: &str = "crawl_condition";

mod theme {
    use eframe::egui::Color32;

    pub const BG_CANVAS: Color32 = Color32::from_rgb(245, 247, 250);
    pub const BG_SURFACE: Color32 = Color32::from_rgb(255, 255, 255);
    pub const BG_INSET: Color32 = Color32::from_rgb(248, 250, 252);
    pub const BG_HOVER: Color32 = Color32::from_rgb(238, 242, 247);
    pub const BORDER: Color32 = Color32::from_rgb(226, 232, 240);

    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(15, 23, 42);
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(71, 85, 105);
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(100, 116, 139);

    pub const PRIMARY: Color32 = Color32::from_rgb(37, 99, 235);
    pub const PRIMARY_BG: Color32 = Color32::from_rgb(239, 246, 255);

    pub const GREEN: Color32 = Color32::from_rgb(5, 150, 105);
    pub const GREEN_BTN: Color32 = Color32::from_rgb(16, 150, 98);
    pub const GREEN_BG: Color32 = Color32::from_rgb(236, 253, 245);

    pub const AMBER: Color32 = Color32::from_rgb(180, 83, 9);

    pub const ROSE: Color32 = Color32::from_rgb(225, 29, 72);
    pub const ROSE_BTN: Color32 = Color32::from_rgb(220, 38, 38);
    pub const ROSE_BG: Color32 = Color32::from_rgb(255, 241, 242);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkspaceView {
    Split,
    TerminalOnly,
    TableOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DocTypeTableFilter {
    All,
    Pdf,
    Word,
    Excel,
}

impl DocTypeTableFilter {
    fn label(&self) -> &'static str {
        match self {
            DocTypeTableFilter::All => "Tất cả",
            DocTypeTableFilter::Pdf => "PDF",
            DocTypeTableFilter::Word => "Word",
            DocTypeTableFilter::Excel => "Excel",
        }
    }

    fn matches(&self, ext: &str) -> bool {
        let lower = ext.to_ascii_lowercase();
        match self {
            DocTypeTableFilter::All => true,
            DocTypeTableFilter::Pdf => lower == "pdf",
            DocTypeTableFilter::Word => lower == "doc" || lower == "docx",
            DocTypeTableFilter::Excel => lower == "xls" || lower == "xlsx",
        }
    }
}

pub struct GovCrawlerApp {
    rt: Runtime,
    db_path: PathBuf,
    output_dir: Option<PathBuf>,
    max_files_input: String,
    category_filter: SourceCategoryFilter,
    allowed_types: AllowedFileTypes,
    condition_input: String,
    saved_condition: String,
    show_constraints: bool,
    view_mode: WorkspaceView,
    doc_type_filter: DocTypeTableFilter,
    search_query: String,

    is_running: bool,
    cancel_flag: Arc<AtomicBool>,
    rx: Option<UnboundedReceiver<CrawlerEvent>>,

    logs: Vec<LogEntry>,
    stats: CrawlStats,
    total_in_db: usize,
    recent_docs: Vec<DocumentRecord>,
    status_banner: Option<(String, bool)>,
}

impl GovCrawlerApp {
    pub fn new(cc: &eframe::CreationContext<'_>, rt: Runtime, db_path: PathBuf) -> Self {
        configure_vietnamese_fonts(&cc.egui_ctx);
        apply_compact_light_theme(&cc.egui_ctx);

        let mut output_dir = None;
        let mut allowed_types = AllowedFileTypes::default();
        let mut saved_condition = String::new();
        let mut total_in_db = 0;
        let mut recent_docs = Vec::new();
        let mut init_logs = Vec::new();

        match Database::open(&db_path) {
            Ok(db) => {
                if let Ok(Some(saved_path)) = db.get_setting(SETTING_OUTPUT_DIR) {
                    if !saved_path.trim().is_empty() {
                        output_dir = Some(PathBuf::from(&saved_path));
                    }
                }
                if let Ok(Some(saved_types)) = db.get_setting(SETTING_ALLOWED_TYPES) {
                    allowed_types = AllowedFileTypes::from_setting_string(&saved_types);
                }
                if let Ok(Some(cond)) = db.get_setting(SETTING_CRAWL_CONDITION) {
                    saved_condition = cond.trim().to_string();
                }
                total_in_db = db.count_documents().unwrap_or(0);
                recent_docs = db.list_recent_documents(150).unwrap_or_default();
                init_logs.push(LogEntry {
                    timestamp: Local::now().format("%H:%M:%S").to_string(),
                    level: LogLevel::Info,
                    message: format!(
                        "Hệ thống sẵn sàng. CSDL hiện có {} biểu mẫu đã kiểm định.",
                        total_in_db
                    ),
                });
            }
            Err(e) => {
                init_logs.push(LogEntry {
                    timestamp: Local::now().format("%H:%M:%S").to_string(),
                    level: LogLevel::Error,
                    message: format!("Lỗi khởi tạo SQLite: {e}"),
                });
            }
        }

        Self {
            rt,
            db_path,
            output_dir,
            max_files_input: "10".to_string(),
            category_filter: SourceCategoryFilter::All,
            allowed_types,
            condition_input: saved_condition.clone(),
            saved_condition,
            show_constraints: true,
            view_mode: WorkspaceView::Split,
            doc_type_filter: DocTypeTableFilter::All,
            search_query: String::new(),
            is_running: false,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            rx: None,
            logs: init_logs,
            stats: CrawlStats::default(),
            total_in_db,
            recent_docs,
            status_banner: None,
        }
    }

    fn save_allowed_types(&self) {
        if let Ok(db) = Database::open(&self.db_path) {
            let _ = db.set_setting(SETTING_ALLOWED_TYPES, &self.allowed_types.to_setting_string());
        }
    }

    fn save_condition(&mut self, log_change: bool) {
        let trimmed = self.condition_input.trim().to_string();
        if let Ok(db) = Database::open(&self.db_path) {
            let _ = db.set_setting(SETTING_CRAWL_CONDITION, &trimmed);
        }
        self.saved_condition = trimmed.clone();
        self.condition_input = trimmed.clone();
        if log_change {
            if trimmed.is_empty() {
                self.push_log(
                    LogLevel::Info,
                    "Đã lưu điều kiện: Không giới hạn (cào mọi form điền).".to_string(),
                );
            } else {
                self.push_log(
                    LogLevel::Info,
                    format!("Đã lưu điều kiện cào: \"{}\"", trimmed),
                );
            }
        }
    }

    fn pick_output_folder(&mut self) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new().set_title("Chọn thư mục lưu biểu mẫu");
        if let Some(ref current) = self.output_dir {
            if current.exists() {
                dialog = dialog.set_directory(current);
            }
        }

        if let Some(folder) = dialog.pick_folder() {
            if let Ok(db) = Database::open(&self.db_path) {
                let _ = db.set_setting(SETTING_OUTPUT_DIR, &folder.to_string_lossy());
            }
            self.output_dir = Some(folder.clone());
            self.push_log(
                LogLevel::Info,
                format!("Đã cập nhật thư mục lưu: {}", folder.display()),
            );
            Some(folder)
        } else {
            None
        }
    }

    fn start_crawl(&mut self) {
        if self.is_running {
            return;
        }

        if !self.allowed_types.any_selected() {
            self.status_banner = Some((
                "Vui lòng chọn ít nhất 1 định dạng (PDF, DOC/DOCX, XLS/XLSX).".to_string(),
                true,
            ));
            return;
        }

        let max_files: usize = match self.max_files_input.trim().parse::<usize>() {
            Ok(n) if n > 0 && n <= 1000 => n,
            _ => {
                self.status_banner = Some((
                    "Số lượng tệp hợp lệ phải từ 1 đến 1000.".to_string(),
                    true,
                ));
                return;
            }
        };

        let chosen_dir = match self.output_dir.clone() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => {
                self.push_log(
                    LogLevel::Info,
                    "Chưa có thư mục lưu. Đang mở hộp thoại chọn thư mục...".to_string(),
                );
                match self.pick_output_folder() {
                    Some(p) => p,
                    None => {
                        self.status_banner = Some((
                            "Cần chọn thư mục lưu trước khi bắt đầu.".to_string(),
                            true,
                        ));
                        return;
                    }
                }
            }
        };

        if let Err(e) = std::fs::create_dir_all(&chosen_dir) {
            self.status_banner = Some((
                format!("Không tạo được thư mục {}: {e}", chosen_dir.display()),
                true,
            ));
            return;
        }

        self.save_allowed_types();
        self.save_condition(false);
        self.status_banner = None;
        self.stats = CrawlStats::default();
        self.is_running = true;
        self.cancel_flag = Arc::new(AtomicBool::new(false));

        let (tx, rx) = mpsc::unbounded_channel();
        self.rx = Some(rx);

        let config = CrawlConfig {
            output_dir: chosen_dir,
            max_files,
            category_filter: self.category_filter,
            allowed_types: self.allowed_types.clone(),
            custom_condition: self.saved_condition.clone(),
        };
        let db_path = self.db_path.clone();
        let cancel_flag = Arc::clone(&self.cancel_flag);

        self.rt.spawn(async move {
            run_crawl_job(config, db_path, cancel_flag, tx).await;
        });
    }

    fn stop_crawl(&mut self) {
        if self.is_running {
            self.cancel_flag.store(true, Ordering::Relaxed);
            self.push_log(
                LogLevel::Warn,
                "Đang gửi tín hiệu dừng phiên cào...".to_string(),
            );
        }
    }

    fn push_log(&mut self, level: LogLevel, message: String) {
        self.logs.push(LogEntry {
            timestamp: Local::now().format("%H:%M:%S").to_string(),
            level,
            message,
        });
        if self.logs.len() > 2000 {
            let excess = self.logs.len() - 2000;
            self.logs.drain(0..excess);
        }
    }

    fn poll_events(&mut self) {
        let mut finished = false;
        let mut events = Vec::new();

        if let Some(ref mut rx) = self.rx {
            while let Ok(ev) = rx.try_recv() {
                events.push(ev);
            }
        }

        for ev in events {
            match ev {
                CrawlerEvent::Log(entry) => self.logs.push(entry),
                CrawlerEvent::Stats(s) => self.stats = s,
                CrawlerEvent::DocumentSaved(doc) => {
                    self.total_in_db += 1;
                    self.recent_docs.insert(0, doc);
                    if self.recent_docs.len() > 200 {
                        self.recent_docs.truncate(200);
                    }
                }
                CrawlerEvent::Finished { stopped_by_user } => {
                    finished = true;
                    if stopped_by_user {
                        self.status_banner = Some(("Đã dừng phiên cào.".to_string(), false));
                    } else {
                        self.status_banner = Some((
                            format!("Hoàn tất: đã lưu {} biểu mẫu.", self.stats.downloaded),
                            false,
                        ));
                    }
                }
            }
        }

        if finished {
            self.is_running = false;
            self.rx = None;
        }
    }

    fn render_top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("GovForm Crawler VN")
                    .size(16.0)
                    .strong()
                    .color(theme::TEXT_PRIMARY),
            );
            ui.label(
                egui::RichText::new("Thu thập Biểu mẫu Điền Chính phủ (.gov.vn)")
                    .size(12.0)
                    .color(theme::TEXT_MUTED),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (badge_text, badge_bg, badge_fg) = if self.is_running {
                    ("● Đang cào", theme::GREEN_BG, theme::GREEN)
                } else {
                    ("● Sẵn sàng", theme::PRIMARY_BG, theme::PRIMARY)
                };
                render_pill_badge(ui, badge_text, badge_bg, badge_fg);

                render_pill_badge(
                    ui,
                    &format!("CSDL: {} tệp", self.total_in_db),
                    theme::BG_INSET,
                    theme::TEXT_SECONDARY,
                );

                if render_chip(
                    ui,
                    if self.show_constraints {
                        "Ẩn ràng buộc"
                    } else {
                        "Hiện ràng buộc"
                    },
                    self.show_constraints,
                    theme::PRIMARY,
                    theme::PRIMARY_BG,
                ) {
                    self.show_constraints = !self.show_constraints;
                }

                if let Some(ref path) = self.output_dir {
                    if ui.small_button("📂 Mở thư mục").clicked() {
                        let _ = Command::new("explorer").arg(path).spawn();
                    }
                }
            });
        });
    }

    fn render_sidebar(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical()
            .id_salt("sidebar_scroll")
            .show(ui, |ui| {
                ui.set_width(ui.available_width());

                // BƯỚC 1: Thư mục lưu
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        step_badge(ui, "1");
                        ui.label(
                            egui::RichText::new("Thư mục lưu tệp")
                                .size(12.5)
                                .strong()
                                .color(theme::TEXT_PRIMARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_enabled_ui(!self.is_running, |ui| {
                                let label = if self.output_dir.is_some() {
                                    "Đổi"
                                } else {
                                    "Chọn..."
                                };
                                if ui.small_button(label).clicked() {
                                    self.pick_output_folder();
                                }
                            });
                        });
                    });
                    ui.add_space(4.0);
                    match &self.output_dir {
                        Some(path) => {
                            let s = path.to_string_lossy().to_string();
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(s)
                                        .monospace()
                                        .size(11.0)
                                        .color(theme::GREEN),
                                )
                                .wrap(),
                            );
                        }
                        None => {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new("Chưa chọn (sẽ hỏi khi bấm Bắt đầu)")
                                        .size(11.5)
                                        .color(theme::AMBER),
                                )
                                .wrap(),
                            );
                        }
                    }
                });

                ui.add_space(8.0);

                // BƯỚC 2: Chọn dạng tài liệu
                self.render_file_types_card(ui);

                ui.add_space(8.0);

                // BƯỚC 3: Điều kiện lọc & Từ khóa đã lưu
                self.render_condition_card(ui);

                ui.add_space(8.0);

                // BƯỚC 4: Nguồn & Số lượng
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        step_badge(ui, "4");
                        ui.label(
                            egui::RichText::new("Nguồn & Số lượng")
                                .size(12.5)
                                .strong()
                                .color(theme::TEXT_PRIMARY),
                        );
                    });
                    ui.add_space(5.0);

                    ui.add_enabled_ui(!self.is_running, |ui| {
                        egui::ComboBox::from_id_salt("category_filter")
                            .selected_text(self.category_filter.label())
                            .width(ui.available_width())
                            .show_ui(ui, |ui| {
                                for &variant in SourceCategoryFilter::all_variants() {
                                    ui.selectable_value(
                                        &mut self.category_filter,
                                        variant,
                                        variant.label(),
                                    );
                                }
                            });
                    });

                    ui.add_space(7.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Số tệp cần cào đủ:")
                                .size(12.0)
                                .color(theme::TEXT_SECONDARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_enabled(
                                !self.is_running,
                                egui::TextEdit::singleline(&mut self.max_files_input)
                                    .desired_width(48.0)
                                    .horizontal_align(egui::Align::Center),
                            );
                        });
                    });

                    ui.add_space(4.0);
                    ui.add_enabled_ui(!self.is_running, |ui| {
                        ui.horizontal(|ui| {
                            for preset in ["5", "10", "25", "50", "100"] {
                                let active = self.max_files_input.trim() == preset;
                                if render_chip(
                                    ui,
                                    preset,
                                    active,
                                    theme::PRIMARY,
                                    theme::PRIMARY_BG,
                                ) {
                                    self.max_files_input = preset.to_string();
                                }
                            }
                        });
                    });
                });

                ui.add_space(10.0);

                // Nút Bắt đầu / Dừng
                if self.is_running {
                    let stop_btn = egui::Button::new(
                        egui::RichText::new("⏹  Dừng cào")
                            .size(13.5)
                            .strong()
                            .color(egui::Color32::WHITE),
                    )
                    .fill(theme::ROSE_BTN)
                    .stroke(egui::Stroke::NONE)
                    .rounding(7.0)
                    .min_size(egui::vec2(ui.available_width(), 38.0));
                    if ui.add(stop_btn).clicked() {
                        self.stop_crawl();
                    }
                } else {
                    let start_btn = egui::Button::new(
                        egui::RichText::new("▶  Bắt đầu cào biểu mẫu")
                            .size(13.5)
                            .strong()
                            .color(egui::Color32::WHITE),
                    )
                    .fill(theme::GREEN_BTN)
                    .stroke(egui::Stroke::NONE)
                    .rounding(7.0)
                    .min_size(egui::vec2(ui.available_width(), 38.0));
                    if ui.add(start_btn).clicked() {
                        self.start_crawl();
                    }
                }

                if let Some((ref msg, is_err)) = self.status_banner {
                    ui.add_space(6.0);
                    let (bg, fg) = if is_err {
                        (theme::ROSE_BG, theme::ROSE)
                    } else {
                        (theme::GREEN_BG, theme::GREEN)
                    };
                    egui::Frame::none()
                        .fill(bg)
                        .stroke(egui::Stroke::new(1.0_f32, fg.gamma_multiply(0.35)))
                        .rounding(6.0)
                        .inner_margin(8.0)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(msg).size(11.5).strong().color(fg),
                                )
                                .wrap(),
                            );
                        });
                }
            });
    }

    fn render_file_types_card(&mut self, ui: &mut egui::Ui) {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                step_badge(ui, "2");
                ui.label(
                    egui::RichText::new("Định dạng tài liệu")
                        .size(12.5)
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(!self.is_running, |ui| {
                        if ui.small_button("Bỏ chọn").clicked() {
                            self.allowed_types = AllowedFileTypes {
                                pdf: false,
                                docx: false,
                                doc: false,
                                xlsx: false,
                                xls: false,
                            };
                            self.save_allowed_types();
                        }
                        if ui.small_button("Tất cả").clicked() {
                            self.allowed_types = AllowedFileTypes::default();
                            self.save_allowed_types();
                        }
                    });
                });
            });

            ui.add_space(6.0);
            let mut changed = false;

            ui.add_enabled_ui(!self.is_running, |ui| {
                // PDF
                ui.horizontal(|ui| {
                    changed |= ui.checkbox(&mut self.allowed_types.pdf, "PDF").changed();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if render_chip(
                            ui,
                            ".pdf",
                            self.allowed_types.pdf,
                            theme::ROSE,
                            theme::ROSE_BG,
                        ) {
                            self.allowed_types.pdf = !self.allowed_types.pdf;
                            changed = true;
                        }
                    });
                });

                // Word (DOC / DOCX)
                let mut word_all = self.allowed_types.doc && self.allowed_types.docx;
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut word_all, "Word").changed() {
                        self.allowed_types.doc = word_all;
                        self.allowed_types.docx = word_all;
                        changed = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if render_chip(
                            ui,
                            ".docx",
                            self.allowed_types.docx,
                            theme::PRIMARY,
                            theme::PRIMARY_BG,
                        ) {
                            self.allowed_types.docx = !self.allowed_types.docx;
                            changed = true;
                        }
                        if render_chip(
                            ui,
                            ".doc",
                            self.allowed_types.doc,
                            theme::PRIMARY,
                            theme::PRIMARY_BG,
                        ) {
                            self.allowed_types.doc = !self.allowed_types.doc;
                            changed = true;
                        }
                    });
                });

                // Excel (XLS / XLSX)
                let mut excel_all = self.allowed_types.xls && self.allowed_types.xlsx;
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut excel_all, "Excel").changed() {
                        self.allowed_types.xls = excel_all;
                        self.allowed_types.xlsx = excel_all;
                        changed = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if render_chip(
                            ui,
                            ".xlsx",
                            self.allowed_types.xlsx,
                            theme::GREEN,
                            theme::GREEN_BG,
                        ) {
                            self.allowed_types.xlsx = !self.allowed_types.xlsx;
                            changed = true;
                        }
                        if render_chip(
                            ui,
                            ".xls",
                            self.allowed_types.xls,
                            theme::GREEN,
                            theme::GREEN_BG,
                        ) {
                            self.allowed_types.xls = !self.allowed_types.xls;
                            changed = true;
                        }
                    });
                });
            });

            if changed {
                self.save_allowed_types();
            }

            if !self.allowed_types.any_selected() {
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("⚠ Chọn ít nhất 1 định dạng")
                        .size(11.0)
                        .color(theme::AMBER),
                );
            }
        });
    }

    fn render_condition_card(&mut self, ui: &mut egui::Ui) {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                step_badge(ui, "3");
                ui.label(
                    egui::RichText::new("Điều kiện lọc")
                        .size(12.5)
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(!self.is_running, |ui| {
                        if !self.condition_input.is_empty() && ui.small_button("Xóa").clicked() {
                            self.condition_input.clear();
                            self.save_condition(true);
                        }
                        if ui.small_button("Lưu").clicked() {
                            self.save_condition(true);
                        }
                    });
                });
            });

            ui.add_space(4.0);
            ui.add_enabled(
                !self.is_running,
                egui::TextEdit::singleline(&mut self.condition_input)
                    .hint_text("VD: tờ khai thuế, đơn xin, bảo hiểm...")
                    .desired_width(ui.available_width()),
            );

            ui.add_space(5.0);
            egui::Frame::none()
                .fill(theme::BG_INSET)
                .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
                .rounding(5.0)
                .inner_margin(egui::Margin::symmetric(7.0, 5.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        egui::RichText::new("Điều kiện đã yêu cầu trước đó:")
                            .size(10.5)
                            .color(theme::TEXT_MUTED),
                    );
                    if self.saved_condition.is_empty() {
                        ui.label(
                            egui::RichText::new("Không có (cào mọi form điền)")
                                .size(11.5)
                                .color(theme::TEXT_SECONDARY),
                        );
                    } else {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&self.saved_condition)
                                    .size(11.5)
                                    .strong()
                                    .color(theme::PRIMARY),
                            )
                            .wrap(),
                        );
                    }
                });
        });
    }

    fn render_compact_status_bar(&self, ui: &mut egui::Ui) {
        let target_num = self
            .max_files_input
            .trim()
            .parse::<usize>()
            .unwrap_or(1)
            .max(1);
        let progress = (self.stats.downloaded as f32 / target_num as f32).min(1.0);

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                stat_inline(
                    ui,
                    "Đã tải:",
                    &format!("{}/{}", self.stats.downloaded, target_num),
                    theme::GREEN,
                );
                ui.separator();
                stat_inline(
                    ui,
                    "Trang quét:",
                    &self.stats.pages_scanned.to_string(),
                    theme::PRIMARY,
                );
                ui.separator();
                stat_inline(
                    ui,
                    "Trùng bỏ qua:",
                    &self.stats.skipped_duplicate.to_string(),
                    theme::AMBER,
                );
                ui.separator();
                stat_inline(
                    ui,
                    "Từ chối / Lỗi:",
                    &format!("{}/{}", self.stats.rejected_invalid, self.stats.failed),
                    theme::ROSE,
                );
            });
            ui.add_space(5.0);
            ui.add(
                egui::ProgressBar::new(progress)
                    .desired_height(6.0)
                    .fill(theme::GREEN_BTN),
            );
        });
    }

    fn render_constraints_panel(&self, ui: &mut egui::Ui) {
        let types_label = if self.allowed_types.any_selected() {
            self.allowed_types.selected_labels().join(", ")
        } else {
            "Chưa chọn".to_string()
        };
        let cond_label = if self.saved_condition.is_empty() {
            "Mọi form điền".to_string()
        } else {
            self.saved_condition.clone()
        };
        let max_mb = MAX_FORM_FILE_BYTES as f64 / (1024.0 * 1024.0);

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Ràng buộc đang áp dụng")
                        .size(12.0)
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                );
                ui.label(
                    egui::RichText::new("• Tự động kiểm tra trước khi tải và lưu")
                        .size(11.0)
                        .color(theme::TEXT_MUTED),
                );
            });
            ui.add_space(5.0);

            ui.horizontal_wrapped(|ui| {
                render_pill_badge(
                    ui,
                    "✓ Chỉ form điền (loại báo cáo, phụ lục, hướng dẫn, văn bản dài)",
                    theme::GREEN_BG,
                    theme::GREEN,
                );
                render_pill_badge(
                    ui,
                    &format!("✓ PDF ≤ {} trang • ≤ {:.0} MB", MAX_FORM_PDF_PAGES, max_mb),
                    theme::GREEN_BG,
                    theme::GREEN,
                );
                render_pill_badge(
                    ui,
                    "✓ Chính thống (.gov.vn / vbpl.vn) • Kiểm định 5/5",
                    theme::PRIMARY_BG,
                    theme::PRIMARY,
                );
                render_pill_badge(
                    ui,
                    "✓ Không cào trùng (URL + SHA-256 + ổ đĩa)",
                    theme::PRIMARY_BG,
                    theme::PRIMARY,
                );
                render_pill_badge(
                    ui,
                    &format!("✓ {} luồng • Cào đủ số lượng", CRAWL_CONCURRENCY),
                    theme::BG_INSET,
                    theme::TEXT_SECONDARY,
                );
                render_pill_badge(
                    ui,
                    &format!("Định dạng: {}", types_label),
                    theme::BG_INSET,
                    theme::TEXT_PRIMARY,
                );
                render_pill_badge(
                    ui,
                    &format!("Điều kiện: {}", cond_label),
                    theme::PRIMARY_BG,
                    theme::PRIMARY,
                );
            });
        });
    }

    fn render_workspace_toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (mode, label) in [
                (WorkspaceView::Split, "Tổng quan"),
                (WorkspaceView::TerminalOnly, "Nhật ký"),
                (WorkspaceView::TableOnly, "Danh sách tệp"),
            ] {
                if render_chip(
                    ui,
                    label,
                    self.view_mode == mode,
                    theme::PRIMARY,
                    theme::PRIMARY_BG,
                ) {
                    self.view_mode = mode;
                }
            }

            if self.view_mode != WorkspaceView::TerminalOnly {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !self.search_query.is_empty() && ui.small_button("✕").clicked() {
                        self.search_query.clear();
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut self.search_query)
                            .hint_text("Tìm Bộ, số hiệu, tên tệp...")
                            .desired_width(185.0),
                    );
                    ui.add_space(6.0);
                    for filter in [
                        DocTypeTableFilter::Excel,
                        DocTypeTableFilter::Word,
                        DocTypeTableFilter::Pdf,
                        DocTypeTableFilter::All,
                    ] {
                        if render_chip(
                            ui,
                            filter.label(),
                            self.doc_type_filter == filter,
                            theme::GREEN,
                            theme::GREEN_BG,
                        ) {
                            self.doc_type_filter = filter;
                        }
                    }
                });
            }
        });
    }

    fn render_terminal(&mut self, ui: &mut egui::Ui, max_height: f32) {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Nhật ký hoạt động")
                        .size(12.0)
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Xóa log").clicked() {
                        self.logs.clear();
                    }
                });
            });

            ui.add_space(4.0);
            egui::Frame::none()
                .fill(theme::BG_INSET)
                .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
                .rounding(6.0)
                .inner_margin(8.0)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("terminal_scroll")
                        .max_height(max_height)
                        .min_scrolled_height(max_height.min(130.0))
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            for entry in &self.logs {
                                let level_color = match entry.level {
                                    LogLevel::Info => theme::TEXT_SECONDARY,
                                    LogLevel::Success => theme::GREEN,
                                    LogLevel::Warn => theme::AMBER,
                                    LogLevel::Error => theme::ROSE,
                                };
                                let line = format!(
                                    "[{}] [{}] {}",
                                    entry.timestamp,
                                    entry.level.as_str(),
                                    entry.message
                                );
                                ui.label(
                                    egui::RichText::new(line)
                                        .monospace()
                                        .size(11.5)
                                        .color(level_color),
                                );
                            }
                        });
                });
        });
    }

    fn render_documents_table(&mut self, ui: &mut egui::Ui) {
        let query_lower = self.search_query.trim().to_ascii_lowercase();

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new(format!("Biểu mẫu đã lưu ({})", self.total_in_db))
                    .size(12.0)
                    .strong()
                    .color(theme::TEXT_PRIMARY),
            );

            ui.add_space(4.0);
            egui::Frame::none()
                .fill(theme::BG_INSET)
                .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
                .rounding(6.0)
                .inner_margin(6.0)
                .show(ui, |ui| {
                    egui::ScrollArea::both()
                        .id_salt("docs_table_scroll")
                        .show(ui, |ui| {
                            egui::Grid::new("docs_grid")
                                .striped(true)
                                .spacing([12.0, 6.0])
                                .show(ui, |ui| {
                                    for header in [
                                        "Bộ / Cơ quan",
                                        "Phân loại",
                                        "Số hiệu",
                                        "Tên tệp",
                                        "Loại",
                                        "Kiểm định",
                                        "Dung lượng",
                                        "",
                                    ] {
                                        ui.label(
                                            egui::RichText::new(header)
                                                .size(11.5)
                                                .strong()
                                                .color(theme::TEXT_MUTED),
                                        );
                                    }
                                    ui.end_row();

                                    for doc in &self.recent_docs {
                                        if !self.doc_type_filter.matches(&doc.file_ext) {
                                            continue;
                                        }
                                        if !query_lower.is_empty() {
                                            let hay = format!(
                                                "{} {} {} {}",
                                                doc.ministry,
                                                doc.category,
                                                doc.decree_number,
                                                doc.file_name
                                            )
                                            .to_ascii_lowercase();
                                            if !hay.contains(&query_lower) {
                                                continue;
                                            }
                                        }
                                        ui.label(
                                            egui::RichText::new(&doc.ministry)
                                                .size(12.0)
                                                .color(theme::TEXT_PRIMARY),
                                        );
                                        ui.label(
                                            egui::RichText::new(&doc.category)
                                                .size(12.0)
                                                .color(theme::TEXT_SECONDARY),
                                        );
                                        ui.label(
                                            egui::RichText::new(&doc.decree_number)
                                                .size(12.0)
                                                .color(theme::TEXT_PRIMARY),
                                        );
                                        ui.label(
                                            egui::RichText::new(&doc.file_name)
                                                .size(12.0)
                                                .color(theme::TEXT_PRIMARY),
                                        );

                                        let ext_upper = doc.file_ext.to_ascii_uppercase();
                                        let (ext_bg, ext_fg) = match ext_upper.as_str() {
                                            "PDF" => (theme::ROSE_BG, theme::ROSE),
                                            "DOC" | "DOCX" => (theme::PRIMARY_BG, theme::PRIMARY),
                                            "XLS" | "XLSX" => (theme::GREEN_BG, theme::GREEN),
                                            _ => (theme::BG_HOVER, theme::TEXT_SECONDARY),
                                        };
                                        render_pill_badge(ui, &ext_upper, ext_bg, ext_fg);

                                        ui.label(
                                            egui::RichText::new(&doc.inspection_status)
                                                .size(11.5)
                                                .color(theme::GREEN),
                                        );
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{:.1} KB",
                                                doc.file_size as f64 / 1024.0
                                            ))
                                            .size(11.5)
                                            .color(theme::TEXT_SECONDARY),
                                        );
                                        if ui.small_button("Mở").clicked() {
                                            let _ = Command::new("explorer")
                                                .args(["/select,", &doc.file_path])
                                                .spawn();
                                        }
                                        ui.end_row();
                                    }
                                });
                        });
                });
        });
    }
}

impl eframe::App for GovCrawlerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events();
        if self.is_running {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }

        egui::TopBottomPanel::top("top_header")
            .frame(
                egui::Frame::none()
                    .fill(theme::BG_SURFACE)
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
                    .inner_margin(egui::Margin::symmetric(14.0, 8.0)),
            )
            .show(ctx, |ui| {
                self.render_top_bar(ui);
            });

        egui::SidePanel::left("control_sidebar")
            .resizable(false)
            .exact_width(292.0)
            .frame(
                egui::Frame::none()
                    .fill(theme::BG_CANVAS)
                    .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
                    .inner_margin(10.0),
            )
            .show(ctx, |ui| {
                self.render_sidebar(ui);
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(theme::BG_CANVAS)
                    .inner_margin(10.0),
            )
            .show(ctx, |ui| {
                self.render_compact_status_bar(ui);
                ui.add_space(6.0);
                if self.show_constraints {
                    self.render_constraints_panel(ui);
                    ui.add_space(6.0);
                }
                self.render_workspace_toolbar(ui);
                ui.add_space(6.0);

                match self.view_mode {
                    WorkspaceView::Split => {
                        self.render_terminal(ui, 130.0);
                        ui.add_space(6.0);
                        self.render_documents_table(ui);
                    }
                    WorkspaceView::TerminalOnly => {
                        let avail = (ui.available_height() - 42.0).max(180.0);
                        self.render_terminal(ui, avail);
                    }
                    WorkspaceView::TableOnly => {
                        self.render_documents_table(ui);
                    }
                }
            });
    }
}

fn card_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(theme::BG_SURFACE)
        .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
        .rounding(8.0)
        .inner_margin(10.0)
}

fn step_badge(ui: &mut egui::Ui, num: &str) {
    egui::Frame::none()
        .fill(theme::PRIMARY_BG)
        .rounding(9.0)
        .inner_margin(egui::Margin::symmetric(6.0, 1.0))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(num)
                    .size(10.5)
                    .strong()
                    .color(theme::PRIMARY),
            );
        });
}

fn render_pill_badge(
    ui: &mut egui::Ui,
    text: &str,
    bg: egui::Color32,
    fg: egui::Color32,
) {
    egui::Frame::none()
        .fill(bg)
        .rounding(10.0)
        .inner_margin(egui::Margin::symmetric(8.0, 2.0))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(11.0).strong().color(fg));
        });
}

fn render_chip(
    ui: &mut egui::Ui,
    label: &str,
    selected: bool,
    accent_fg: egui::Color32,
    accent_bg: egui::Color32,
) -> bool {
    let (fill, stroke, text_color) = if selected {
        (
            accent_bg,
            egui::Stroke::new(1.0_f32, accent_fg.gamma_multiply(0.55)),
            accent_fg,
        )
    } else {
        (
            theme::BG_INSET,
            egui::Stroke::new(1.0_f32, theme::BORDER),
            theme::TEXT_SECONDARY,
        )
    };

    let btn = egui::Button::new(egui::RichText::new(label).size(11.5).strong().color(text_color))
        .fill(fill)
        .stroke(stroke)
        .rounding(5.0);
    ui.add(btn).clicked()
}

fn stat_inline(ui: &mut egui::Ui, label: &str, value: &str, color: egui::Color32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(
            egui::RichText::new(label)
                .size(12.0)
                .color(theme::TEXT_MUTED),
        );
        ui.label(egui::RichText::new(value).size(12.5).strong().color(color));
    });
}

fn apply_compact_light_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(6.0, 5.0);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);

    let mut visuals = egui::Visuals::light();
    visuals.panel_fill = theme::BG_CANVAS;
    visuals.window_fill = theme::BG_SURFACE;
    visuals.extreme_bg_color = theme::BG_SURFACE;
    visuals.faint_bg_color = theme::BG_INSET;
    visuals.window_rounding = 8.0.into();

    visuals.widgets.noninteractive.bg_fill = theme::BG_SURFACE;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, theme::BORDER);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, theme::TEXT_PRIMARY);

    visuals.widgets.inactive.bg_fill = theme::BG_INSET;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, theme::BORDER);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, theme::TEXT_PRIMARY);
    visuals.widgets.inactive.rounding = 5.0.into();

    visuals.widgets.hovered.bg_fill = theme::BG_HOVER;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, theme::PRIMARY);
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, theme::TEXT_PRIMARY);
    visuals.widgets.hovered.rounding = 5.0.into();

    visuals.widgets.active.bg_fill = theme::PRIMARY_BG;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, theme::PRIMARY);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, theme::PRIMARY);
    visuals.widgets.active.rounding = 5.0.into();

    visuals.selection.bg_fill = theme::PRIMARY_BG;
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, theme::PRIMARY);

    style.visuals = visuals;
    ctx.set_style(style);
}

/// Nạp font hệ thống Windows hỗ trợ đầy đủ tiếng Việt có dấu.
fn configure_vietnamese_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    let proportional_candidates = [
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\tahoma.ttf",
    ];
    for path in proportional_candidates {
        if let Ok(data) = std::fs::read(path) {
            fonts.font_data.insert(
                "win_vn_sans".to_string(),
                egui::FontData::from_owned(data),
            );
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "win_vn_sans".to_string());
            break;
        }
    }

    let mono_candidates = [
        r"C:\Windows\Fonts\consola.ttf",
        r"C:\Windows\Fonts\cour.ttf",
    ];
    for path in mono_candidates {
        if let Ok(data) = std::fs::read(path) {
            fonts.font_data.insert(
                "win_vn_mono".to_string(),
                egui::FontData::from_owned(data),
            );
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .insert(0, "win_vn_mono".to_string());
            break;
        }
    }

    ctx.set_fonts(fonts);
}
