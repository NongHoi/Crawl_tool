use crate::config::{CRAWL_CONCURRENCY, MAX_FORM_FILE_BYTES, MAX_FORM_PDF_PAGES};
use crate::converter::{convert_and_sort_folder_with_progress, ConvertSummary};
use crate::crawler::run_crawl_job;
use crate::db::Database;
use crate::models::{
    AllowedFileTypes, CrawlConfig, CrawlStats, CrawlerEvent, DocumentRecord, LogEntry, LogLevel,
    SourceCategoryFilter,
};
use chrono::Local;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

const SETTING_OUTPUT_DIR: &str = "output_dir";
const SETTING_ALLOWED_TYPES: &str = "allowed_types";
const SETTING_CRAWL_CONDITION: &str = "crawl_condition";

const INDEX_HTML: &[u8] = include_bytes!("../web/dist/index.html");
const APP_CSS: &[u8] = include_bytes!("../web/dist/assets/app.css");
const APP_JS: &[u8] = include_bytes!("../web/dist/assets/app.js");

pub struct SharedAppState {
    db_path: PathBuf,
    output_dir: Option<PathBuf>,
    max_files: usize,
    category_filter: SourceCategoryFilter,
    allowed_types: AllowedFileTypes,
    saved_condition: String,
    is_running: bool,
    cancel_flag: Arc<AtomicBool>,
    logs: Vec<LogEntry>,
    stats: CrawlStats,
    total_in_db: usize,
    recent_docs: Vec<DocumentRecord>,
    status_banner: Option<(String, bool)>,
    convert_source_dir: Option<PathBuf>,
    is_converting: bool,
    convert_progress: (usize, usize, String),
    convert_result: Option<ConvertSummary>,
}

impl SharedAppState {
    pub fn new(db_path: PathBuf) -> Self {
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

        let convert_source_dir = output_dir.clone();

        Self {
            db_path,
            output_dir,
            max_files: 10,
            category_filter: SourceCategoryFilter::All,
            allowed_types,
            saved_condition,
            is_running: false,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            logs: init_logs,
            stats: CrawlStats::default(),
            total_in_db,
            recent_docs,
            status_banner: None,
            convert_source_dir,
            is_converting: false,
            convert_progress: (0, 0, String::new()),
            convert_result: None,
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

    fn to_json(&self) -> String {
        let mut out = String::with_capacity(8192);
        out.push('{');
        out.push_str(&format!("\"is_running\":{},", self.is_running));
        match &self.output_dir {
            Some(p) => out.push_str(&format!(
                "\"output_dir\":{},",
                json_str(&p.to_string_lossy())
            )),
            None => out.push_str("\"output_dir\":null,"),
        }
        out.push_str(&format!("\"max_files\":{},", self.max_files));
        out.push_str(&format!(
            "\"category_filter\":{},",
            json_str(category_to_id(self.category_filter))
        ));
        out.push_str(&format!(
            "\"saved_condition\":{},",
            json_str(&self.saved_condition)
        ));
        out.push_str(&format!(
            "\"allowed_types\":{{\"pdf\":{},\"docx\":{},\"doc\":{},\"xlsx\":{},\"xls\":{}}},",
            self.allowed_types.pdf,
            self.allowed_types.docx,
            self.allowed_types.doc,
            self.allowed_types.xlsx,
            self.allowed_types.xls
        ));
        out.push_str(&format!(
            "\"stats\":{{\"downloaded\":{},\"skipped_duplicate\":{},\"rejected_invalid\":{},\"failed\":{},\"pages_scanned\":{}}},",
            self.stats.downloaded,
            self.stats.skipped_duplicate,
            self.stats.rejected_invalid,
            self.stats.failed,
            self.stats.pages_scanned
        ));
        out.push_str(&format!("\"total_in_db\":{},", self.total_in_db));
        let db_size = std::fs::metadata(&self.db_path).map(|m| m.len()).unwrap_or(0);
        let db_log_count = Database::open(&self.db_path)
            .ok()
            .and_then(|d| d.count_logs().ok())
            .unwrap_or(0);
        out.push_str(&format!(
            "\"db_info\":{{\"path\":{},\"size_bytes\":{},\"log_count\":{}}},",
            json_str(&self.db_path.to_string_lossy()),
            db_size,
            db_log_count
        ));
        out.push_str(&format!(
            "\"limits\":{{\"max_pdf_pages\":{},\"max_file_mb\":{},\"concurrency\":{}}},",
            MAX_FORM_PDF_PAGES,
            MAX_FORM_FILE_BYTES / (1024 * 1024),
            CRAWL_CONCURRENCY
        ));
        match &self.status_banner {
            Some((msg, is_err)) => out.push_str(&format!(
                "\"status_banner\":{{\"message\":{},\"is_error\":{}}},",
                json_str(msg),
                is_err
            )),
            None => out.push_str("\"status_banner\":null,"),
        }

        // Categories
        out.push_str("\"categories\":[");
        for (i, &cat) in SourceCategoryFilter::all_variants().iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"id\":{},\"label\":{}}}",
                json_str(category_to_id(cat)),
                json_str(cat.label())
            ));
        }
        out.push_str("],");

        // Logs (last 400)
        out.push_str("\"logs\":[");
        let log_start = self.logs.len().saturating_sub(400);
        for (i, entry) in self.logs[log_start..].iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"timestamp\":{},\"level\":{},\"message\":{}}}",
                json_str(&entry.timestamp),
                json_str(entry.level.as_str()),
                json_str(&entry.message)
            ));
        }
        out.push_str("],");

        // Recent docs
        out.push_str("\"recent_docs\":[");
        for (i, doc) in self.recent_docs.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"id\":{},\"title\":{},\"url\":{},\"ministry\":{},\"category\":{},\"decree_number\":{},\"file_name\":{},\"file_ext\":{},\"file_path\":{},\"file_size\":{},\"inspection_status\":{},\"crawled_at\":{}}}",
                doc.id,
                json_str(&doc.title),
                json_str(&doc.url),
                json_str(&doc.ministry),
                json_str(&doc.category),
                json_str(&doc.decree_number),
                json_str(&doc.file_name),
                json_str(&doc.file_ext),
                json_str(&doc.file_path),
                doc.file_size,
                json_str(&doc.inspection_status),
                json_str(&doc.crawled_at)
            ));
        }
        out.push_str("],");

        // Convert state
        out.push_str("\"convert\":{");
        match &self.convert_source_dir {
            Some(p) => out.push_str(&format!(
                "\"source_dir\":{},",
                json_str(&p.to_string_lossy())
            )),
            None => out.push_str("\"source_dir\":null,"),
        }
        out.push_str(&format!("\"is_converting\":{},", self.is_converting));
        out.push_str(&format!(
            "\"progress\":{{\"processed\":{},\"total\":{},\"current_file\":{}}},",
            self.convert_progress.0,
            self.convert_progress.1,
            json_str(&self.convert_progress.2)
        ));
        match &self.convert_result {
            Some(res) => {
                out.push_str(&format!(
                    "\"result\":{{\"master_dir\":{},\"total_converted\":{},\"skipped_existing\":{},\"category_counts\":[",
                    json_str(&res.master_dir),
                    res.total_converted,
                    res.skipped_existing
                ));
                for (i, (label, count)) in res.category_counts.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&format!(
                        "{{\"label\":{},\"count\":{}}}",
                        json_str(label),
                        count
                    ));
                }
                out.push_str("],\"items\":[");
                for (i, it) in res.items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&format!(
                        "{{\"order\":{},\"category_label\":{},\"category_folder\":{},\"doc_number\":{},\"release_date\":{},\"source_name\":{},\"output_name\":{},\"output_path\":{},\"char_count\":{}}}",
                        it.order,
                        json_str(&it.category_label),
                        json_str(&it.category_folder),
                        json_str(&it.doc_number),
                        json_str(&it.release_date),
                        json_str(&it.source_name),
                        json_str(&it.output_name),
                        json_str(&it.output_path),
                        it.char_count
                    ));
                }
                out.push_str("]}}");
            }
            None => out.push_str("\"result\":null"),
        }
        out.push_str("}}");
        out
    }
}

pub async fn run_server(listener: TcpListener, state: Arc<Mutex<SharedAppState>>) {
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            continue;
        };
        let state_c = Arc::clone(&state);
        tokio::spawn(async move {
            handle_connection(stream, state_c).await;
        });
    }
}

async fn handle_connection(mut stream: TcpStream, state: Arc<Mutex<SharedAppState>>) {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];

    let header_end = loop {
        match stream.read(&mut tmp).await {
            Ok(0) | Err(_) => return,
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = find_subsequence(&buf, b"\r\n\r\n") {
                    break pos + 4;
                }
                if buf.len() > 65536 {
                    return;
                }
            }
        }
    };

    let (method, path, content_length) = {
        let header_str = String::from_utf8_lossy(&buf[..header_end]);
        let mut lines = header_str.lines();
        let request_line = lines.next().unwrap_or("");
        let mut parts = request_line.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let path = parts.next().unwrap_or("/").to_string();
        let content_length: usize = lines
            .find_map(|l| {
                let lower = l.to_ascii_lowercase();
                lower
                    .strip_prefix("content-length:")
                    .and_then(|v| v.trim().parse::<usize>().ok())
            })
            .unwrap_or(0);
        (method, path, content_length)
    };

    while buf.len() < header_end + content_length {
        match stream.read(&mut tmp).await {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
        }
    }

    let body_bytes = &buf[header_end..buf.len().min(header_end + content_length)];
    let body_str = String::from_utf8_lossy(body_bytes).into_owned();

    match (method.as_str(), path.as_str()) {
        ("GET", "/") | ("GET", "/index.html") => {
            write_http(&mut stream, "200 OK", "text/html; charset=utf-8", INDEX_HTML).await;
        }
        ("GET", "/assets/app.css") => {
            write_http(&mut stream, "200 OK", "text/css; charset=utf-8", APP_CSS).await;
        }
        ("GET", "/assets/app.js") => {
            write_http(
                &mut stream,
                "200 OK",
                "application/javascript; charset=utf-8",
                APP_JS,
            )
            .await;
        }
        ("GET", "/api/state") => {
            let json = state
                .lock()
                .map(|s| s.to_json())
                .unwrap_or_else(|_| "{}".to_string());
            write_http(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            )
            .await;
        }
        ("POST", "/api/pick-folder") => {
            let current = state.lock().ok().and_then(|s| s.output_dir.clone());
            let picked = tokio::task::spawn_blocking(move || {
                let mut dialog = rfd::FileDialog::new().set_title("Chọn thư mục lưu biểu mẫu");
                if let Some(ref cur) = current {
                    if cur.exists() {
                        dialog = dialog.set_directory(cur);
                    }
                }
                dialog.pick_folder()
            })
            .await
            .ok()
            .flatten();

            let resp = if let Some(folder) = picked {
                if let Ok(mut st) = state.lock() {
                    if let Ok(db) = Database::open(&st.db_path) {
                        let _ = db.set_setting(SETTING_OUTPUT_DIR, &folder.to_string_lossy());
                    }
                    st.output_dir = Some(folder.clone());
                    st.push_log(
                        LogLevel::Info,
                        format!("Đã cập nhật thư mục lưu: {}", folder.display()),
                    );
                }
                format!("{{\"output_dir\":{}}}", json_str(&folder.to_string_lossy()))
            } else {
                "{\"output_dir\":null}".to_string()
            };
            write_http(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                resp.as_bytes(),
            )
            .await;
        }
        ("POST", "/api/open-folder") => {
            if let Ok(st) = state.lock() {
                if let Some(ref p) = st.output_dir {
                    let _ = Command::new("explorer").arg(p).spawn();
                }
            }
            write_http(&mut stream, "200 OK", "application/json", b"{\"ok\":true}").await;
        }
        ("POST", "/api/open-file") => {
            if let Some(fp) = json_get_string(&body_str, "file_path") {
                let _ = Command::new("explorer").args(["/select,", &fp]).spawn();
            }
            write_http(&mut stream, "200 OK", "application/json", b"{\"ok\":true}").await;
        }
        ("POST", "/api/settings/types") => {
            if let Ok(mut st) = state.lock() {
                st.allowed_types = AllowedFileTypes {
                    pdf: json_get_bool(&body_str, "pdf").unwrap_or(st.allowed_types.pdf),
                    docx: json_get_bool(&body_str, "docx").unwrap_or(st.allowed_types.docx),
                    doc: json_get_bool(&body_str, "doc").unwrap_or(st.allowed_types.doc),
                    xlsx: json_get_bool(&body_str, "xlsx").unwrap_or(st.allowed_types.xlsx),
                    xls: json_get_bool(&body_str, "xls").unwrap_or(st.allowed_types.xls),
                };
                if let Ok(db) = Database::open(&st.db_path) {
                    let _ = db.set_setting(
                        SETTING_ALLOWED_TYPES,
                        &st.allowed_types.to_setting_string(),
                    );
                }
            }
            write_http(&mut stream, "200 OK", "application/json", b"{\"ok\":true}").await;
        }
        ("POST", "/api/settings/condition") => {
            let cond = json_get_string(&body_str, "condition")
                .unwrap_or_default()
                .trim()
                .to_string();
            if let Ok(mut st) = state.lock() {
                if let Ok(db) = Database::open(&st.db_path) {
                    let _ = db.set_setting(SETTING_CRAWL_CONDITION, &cond);
                }
                st.saved_condition = cond.clone();
                if cond.is_empty() {
                    st.push_log(
                        LogLevel::Info,
                        "Đã lưu điều kiện: Không giới hạn (cào mọi form điền).".to_string(),
                    );
                } else {
                    st.push_log(
                        LogLevel::Info,
                        format!("Đã lưu điều kiện cào: \"{}\"", cond),
                    );
                }
            }
            write_http(&mut stream, "200 OK", "application/json", b"{\"ok\":true}").await;
        }
        ("POST", "/api/crawl/start") => {
            let resp = start_crawl_from_api(&state, &body_str).await;
            write_http(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                resp.as_bytes(),
            )
            .await;
        }
        ("POST", "/api/crawl/stop") => {
            if let Ok(mut st) = state.lock() {
                if st.is_running {
                    st.cancel_flag.store(true, Ordering::Relaxed);
                    st.push_log(
                        LogLevel::Warn,
                        "Đang gửi tín hiệu dừng phiên cào...".to_string(),
                    );
                }
            }
            write_http(&mut stream, "200 OK", "application/json", b"{\"ok\":true}").await;
        }
        ("POST", "/api/logs/clear") => {
            if let Ok(mut st) = state.lock() {
                st.logs.clear();
            }
            write_http(&mut stream, "200 OK", "application/json", b"{\"ok\":true}").await;
        }
        ("POST", "/api/db/delete-doc") => {
            let resp = handle_db_delete_doc(&state, &body_str);
            write_http(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                resp.as_bytes(),
            )
            .await;
        }
        ("POST", "/api/db/clear-docs") => {
            let resp = handle_db_clear_docs(&state, &body_str);
            write_http(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                resp.as_bytes(),
            )
            .await;
        }
        ("POST", "/api/db/clear-logs") => {
            let resp = handle_db_clear_logs(&state);
            write_http(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                resp.as_bytes(),
            )
            .await;
        }
        ("POST", "/api/db/reset-all") => {
            let resp = handle_db_reset_all(&state, &body_str);
            write_http(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                resp.as_bytes(),
            )
            .await;
        }
        ("POST", "/api/convert/pick-folder") => {
            let current = state.lock().ok().and_then(|s| s.convert_source_dir.clone());
            let picked = tokio::task::spawn_blocking(move || {
                let mut dialog =
                    rfd::FileDialog::new().set_title("Chọn thư mục chứa file muốn chuyển sang TXT");
                if let Some(ref cur) = current {
                    if cur.exists() {
                        dialog = dialog.set_directory(cur);
                    }
                }
                dialog.pick_folder()
            })
            .await
            .ok()
            .flatten();

            let resp = if let Some(folder) = picked {
                if let Ok(mut st) = state.lock() {
                    st.convert_source_dir = Some(folder.clone());
                    st.push_log(
                        LogLevel::Info,
                        format!("Đã chọn thư mục chuyển TXT: {}", folder.display()),
                    );
                }
                format!("{{\"source_dir\":{}}}", json_str(&folder.to_string_lossy()))
            } else {
                "{\"source_dir\":null}".to_string()
            };
            write_http(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                resp.as_bytes(),
            )
            .await;
        }
        ("POST", "/api/convert/run") => {
            let resp = handle_convert_run(&state).await;
            write_http(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                resp.as_bytes(),
            )
            .await;
        }
        ("POST", "/api/convert/open-master") => {
            if let Ok(st) = state.lock() {
                if let Some(ref res) = st.convert_result {
                    let _ = Command::new("explorer").arg(&res.master_dir).spawn();
                }
            }
            write_http(&mut stream, "200 OK", "application/json", b"{\"ok\":true}").await;
        }
        _ => {
            write_http(&mut stream, "404 Not Found", "text/plain", b"Not Found").await;
        }
    }
}

async fn start_crawl_from_api(state: &Arc<Mutex<SharedAppState>>, body: &str) -> String {
    let max_files = json_get_usize(body, "max_files").unwrap_or(10);
    if max_files == 0 || max_files > 1000 {
        return format!(
            "{{\"error\":{}}}",
            json_str("Số lượng tệp hợp lệ phải từ 1 đến 1000.")
        );
    }

    let cond = json_get_string(body, "condition")
        .unwrap_or_default()
        .trim()
        .to_string();
    let cat = json_get_string(body, "category_filter")
        .map(|s| id_to_category(&s))
        .unwrap_or(SourceCategoryFilter::All);

    let (already_running, current_dir, allowed, db_path) = {
        let mut st = match state.lock() {
            Ok(g) => g,
            Err(_) => return "{\"error\":\"Lỗi khóa trạng thái\"}".to_string(),
        };
        if st.is_running {
            return "{\"error\":\"Phiên cào đang chạy.\"}".to_string();
        }
        let types = AllowedFileTypes {
            pdf: json_get_bool(body, "pdf").unwrap_or(st.allowed_types.pdf),
            docx: json_get_bool(body, "docx").unwrap_or(st.allowed_types.docx),
            doc: json_get_bool(body, "doc").unwrap_or(st.allowed_types.doc),
            xlsx: json_get_bool(body, "xlsx").unwrap_or(st.allowed_types.xlsx),
            xls: json_get_bool(body, "xls").unwrap_or(st.allowed_types.xls),
        };
        if !types.any_selected() {
            return format!(
                "{{\"error\":{}}}",
                json_str("Vui lòng chọn ít nhất 1 định dạng (PDF, DOC/DOCX, XLS/XLSX).")
            );
        }
        st.allowed_types = types.clone();
        st.max_files = max_files;
        st.category_filter = cat;
        st.saved_condition = cond.clone();

        if let Ok(db) = Database::open(&st.db_path) {
            let _ = db.set_setting(SETTING_ALLOWED_TYPES, &types.to_setting_string());
            let _ = db.set_setting(SETTING_CRAWL_CONDITION, &cond);
        }

        (
            st.is_running,
            st.output_dir.clone(),
            types,
            st.db_path.clone(),
        )
    };

    if already_running {
        return "{\"error\":\"Phiên cào đang chạy.\"}".to_string();
    }

    let chosen_dir = match current_dir {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => {
            let picked = tokio::task::spawn_blocking(|| {
                rfd::FileDialog::new()
                    .set_title("Chọn thư mục lưu biểu mẫu")
                    .pick_folder()
            })
            .await
            .ok()
            .flatten();
            match picked {
                Some(p) => {
                    if let Ok(mut st) = state.lock() {
                        if let Ok(db) = Database::open(&st.db_path) {
                            let _ = db.set_setting(SETTING_OUTPUT_DIR, &p.to_string_lossy());
                        }
                        st.output_dir = Some(p.clone());
                    }
                    p
                }
                None => {
                    return format!(
                        "{{\"error\":{}}}",
                        json_str("Cần chọn thư mục lưu trước khi bắt đầu.")
                    );
                }
            }
        }
    };

    if let Err(e) = std::fs::create_dir_all(&chosen_dir) {
        return format!(
            "{{\"error\":{}}}",
            json_str(&format!(
                "Không tạo được thư mục lưu {}: {e}",
                chosen_dir.display()
            ))
        );
    }

    let cancel_flag = Arc::new(AtomicBool::new(false));
    if let Ok(mut st) = state.lock() {
        st.is_running = true;
        st.stats = CrawlStats::default();
        st.status_banner = None;
        st.cancel_flag = Arc::clone(&cancel_flag);
    }

    let (tx, mut rx) = mpsc::unbounded_channel();
    let config = CrawlConfig {
        output_dir: chosen_dir,
        max_files,
        category_filter: cat,
        allowed_types: allowed,
        custom_condition: cond,
    };

    let state_pump = Arc::clone(state);
    tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            if let Ok(mut st) = state_pump.lock() {
                match ev {
                    CrawlerEvent::Log(entry) => {
                        st.logs.push(entry);
                        if st.logs.len() > 2000 {
                            let excess = st.logs.len() - 2000;
                            st.logs.drain(0..excess);
                        }
                    }
                    CrawlerEvent::Stats(s) => st.stats = s,
                    CrawlerEvent::DocumentSaved(doc) => {
                        st.total_in_db += 1;
                        st.recent_docs.insert(0, doc);
                        if st.recent_docs.len() > 200 {
                            st.recent_docs.truncate(200);
                        }
                    }
                    CrawlerEvent::Finished { stopped_by_user } => {
                        st.is_running = false;
                        if stopped_by_user {
                            st.status_banner = Some(("Đã dừng phiên cào.".to_string(), false));
                        } else {
                            st.status_banner = Some((
                                format!("Hoàn tất: đã lưu {} biểu mẫu.", st.stats.downloaded),
                                false,
                            ));
                        }
                    }
                }
            }
        }
    });

    tokio::spawn(async move {
        run_crawl_job(config, db_path, cancel_flag, tx).await;
    });

    "{\"ok\":true}".to_string()
}

async fn write_http(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8]) {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes()).await;
    let _ = stream.write_all(body).await;
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_get_string(json: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\"");
    let pos = json.find(&pat)?;
    let rest = json[pos + pat.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    if !rest.starts_with('"') {
        return None;
    }
    let mut out = String::new();
    let mut chars = rest[1..].chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            }
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

fn json_get_bool(json: &str, key: &str) -> Option<bool> {
    let pat = format!("\"{key}\"");
    let pos = json.find(&pat)?;
    let rest = json[pos + pat.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn json_get_usize(json: &str, key: &str) -> Option<usize> {
    let pat = format!("\"{key}\"");
    let pos = json.find(&pat)?;
    let rest = json[pos + pat.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<usize>().ok()
}

fn json_get_i64(json: &str, key: &str) -> Option<i64> {
    let pat = format!("\"{key}\"");
    let pos = json.find(&pat)?;
    let rest = json[pos + pat.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let num: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    num.parse::<i64>().ok()
}

fn handle_db_delete_doc(state: &Arc<Mutex<SharedAppState>>, body: &str) -> String {
    let Some(id) = json_get_i64(body, "id") else {
        return "{\"error\":\"Thiếu ID tài liệu.\"}".to_string();
    };
    let delete_file = json_get_bool(body, "delete_file").unwrap_or(false);

    let mut st = match state.lock() {
        Ok(g) => g,
        Err(_) => return "{\"error\":\"Lỗi khóa trạng thái.\"}".to_string(),
    };
    if st.is_running {
        return "{\"error\":\"Không thể xóa DB khi đang cào dữ liệu.\"}".to_string();
    }

    match Database::open(&st.db_path) {
        Ok(db) => match db.delete_document_by_id(id) {
            Ok(file_path) => {
                if delete_file {
                    if let Some(ref fp) = file_path {
                        let _ = std::fs::remove_file(fp);
                    }
                }
                st.recent_docs.retain(|d| d.id != id);
                st.total_in_db = db.count_documents().unwrap_or(0);
                st.push_log(
                    LogLevel::Info,
                    format!("Đã xóa bản ghi #{} khỏi CSDL.", id),
                );
                "{\"ok\":true}".to_string()
            }
            Err(e) => format!("{{\"error\":{}}}", json_str(&format!("Lỗi xóa DB: {e}"))),
        },
        Err(e) => format!("{{\"error\":{}}}", json_str(&format!("Lỗi mở DB: {e}"))),
    }
}

fn handle_db_clear_docs(state: &Arc<Mutex<SharedAppState>>, body: &str) -> String {
    let delete_files = json_get_bool(body, "delete_files").unwrap_or(false);
    let mut st = match state.lock() {
        Ok(g) => g,
        Err(_) => return "{\"error\":\"Lỗi khóa trạng thái.\"}".to_string(),
    };
    if st.is_running {
        return "{\"error\":\"Không thể xóa DB khi đang cào dữ liệu.\"}".to_string();
    }

    match Database::open(&st.db_path) {
        Ok(db) => {
            if delete_files {
                if let Ok(paths) = db.list_all_file_paths() {
                    for p in paths {
                        let _ = std::fs::remove_file(p);
                    }
                }
            }
            match db.clear_all_documents() {
                Ok(n) => {
                    st.recent_docs.clear();
                    st.total_in_db = 0;
                    st.stats = CrawlStats::default();
                    let msg = format!("Đã xóa {n} tài liệu khỏi CSDL.");
                    st.status_banner = Some((msg.clone(), false));
                    st.push_log(LogLevel::Warn, msg);
                    "{\"ok\":true}".to_string()
                }
                Err(e) => format!("{{\"error\":{}}}", json_str(&format!("Lỗi xóa DB: {e}"))),
            }
        }
        Err(e) => format!("{{\"error\":{}}}", json_str(&format!("Lỗi mở DB: {e}"))),
    }
}

fn handle_db_clear_logs(state: &Arc<Mutex<SharedAppState>>) -> String {
    let mut st = match state.lock() {
        Ok(g) => g,
        Err(_) => return "{\"error\":\"Lỗi khóa trạng thái.\"}".to_string(),
    };
    if st.is_running {
        return "{\"error\":\"Không thể xóa DB khi đang cào dữ liệu.\"}".to_string();
    }

    match Database::open(&st.db_path) {
        Ok(db) => match db.clear_all_logs() {
            Ok(n) => {
                st.logs.clear();
                let msg = format!("Đã xóa {n} dòng nhật ký trong CSDL.");
                st.push_log(LogLevel::Info, msg.clone());
                st.status_banner = Some((msg, false));
                "{\"ok\":true}".to_string()
            }
            Err(e) => format!("{{\"error\":{}}}", json_str(&format!("Lỗi xóa log DB: {e}"))),
        },
        Err(e) => format!("{{\"error\":{}}}", json_str(&format!("Lỗi mở DB: {e}"))),
    }
}

fn handle_db_reset_all(state: &Arc<Mutex<SharedAppState>>, body: &str) -> String {
    let delete_files = json_get_bool(body, "delete_files").unwrap_or(false);
    let mut st = match state.lock() {
        Ok(g) => g,
        Err(_) => return "{\"error\":\"Lỗi khóa trạng thái.\"}".to_string(),
    };
    if st.is_running {
        return "{\"error\":\"Không thể đặt lại DB khi đang cào dữ liệu.\"}".to_string();
    }

    match Database::open(&st.db_path) {
        Ok(db) => {
            if delete_files {
                if let Ok(paths) = db.list_all_file_paths() {
                    for p in paths {
                        let _ = std::fs::remove_file(p);
                    }
                }
            }
            match db.reset_all_data() {
                Ok(_) => {
                    st.recent_docs.clear();
                    st.total_in_db = 0;
                    st.logs.clear();
                    st.stats = CrawlStats::default();
                    st.output_dir = None;
                    st.saved_condition.clear();
                    st.allowed_types = AllowedFileTypes::default();
                    let msg = "Đã đặt lại toàn bộ CSDL (tài liệu, nhật ký, cài đặt).".to_string();
                    st.status_banner = Some((msg.clone(), false));
                    st.push_log(LogLevel::Warn, msg);
                    "{\"ok\":true}".to_string()
                }
                Err(e) => format!("{{\"error\":{}}}", json_str(&format!("Lỗi đặt lại DB: {e}"))),
            }
        }
        Err(e) => format!("{{\"error\":{}}}", json_str(&format!("Lỗi mở DB: {e}"))),
    }
}

async fn handle_convert_run(state: &Arc<Mutex<SharedAppState>>) -> String {
    let source_dir = {
        let mut st = match state.lock() {
            Ok(g) => g,
            Err(_) => return "{\"error\":\"Lỗi khóa trạng thái.\"}".to_string(),
        };
        if st.is_converting {
            return "{\"error\":\"Đang trong quá trình chuyển đổi.\"}".to_string();
        }
        let dir = match st.convert_source_dir.clone() {
            Some(d) => d,
            None => {
                return format!(
                    "{{\"error\":{}}}",
                    json_str("Vui lòng chọn thư mục muốn chuyển sang TXT trước.")
                );
            }
        };
        st.is_converting = true;
        st.convert_progress = (0, 0, "Đang quét thư mục...".to_string());
        st.push_log(
            LogLevel::Info,
            format!(
                "Bắt đầu đọc nội dung, chuyển sang TXT và sắp xếp ưu tiên tại: {}",
                dir.display()
            ),
        );
        dir
    };

    let state_prog = Arc::clone(state);
    let result = tokio::task::spawn_blocking(move || {
        convert_and_sort_folder_with_progress(&source_dir, |processed, total, name| {
            if let Ok(mut st) = state_prog.lock() {
                st.convert_progress = (processed, total, name.to_string());
            }
        })
    })
    .await;

    let mut st = match state.lock() {
        Ok(g) => g,
        Err(_) => return "{\"error\":\"Lỗi khóa trạng thái.\"}".to_string(),
    };
    st.is_converting = false;

    match result {
        Ok(Ok(summary)) => {
            let msg = if summary.total_converted == 0 {
                format!(
                    "Không có tệp mới (đã bỏ qua {} tệp đã chuyển trước đó) tại: {}",
                    summary.skipped_existing, summary.master_dir
                )
            } else {
                format!(
                    "Chuyển xong {} tệp mới (bỏ qua {} tệp đã chuyển) vào: {}",
                    summary.total_converted, summary.skipped_existing, summary.master_dir
                )
            };
            st.push_log(LogLevel::Success, msg.clone());
            st.status_banner = Some((msg, false));
            st.convert_result = Some(summary);
            "{\"ok\":true}".to_string()
        }
        Ok(Err(err)) => {
            st.push_log(LogLevel::Error, err.clone());
            format!("{{\"error\":{}}}", json_str(&err))
        }
        Err(e) => {
            let msg = format!("Lỗi luồng chuyển đổi: {e}");
            st.push_log(LogLevel::Error, msg.clone());
            format!("{{\"error\":{}}}", json_str(&msg))
        }
    }
}

fn category_to_id(c: SourceCategoryFilter) -> &'static str {
    match c {
        SourceCategoryFilter::All => "All",
        SourceCategoryFilter::GovernmentDecrees => "GovernmentDecrees",
        SourceCategoryFilter::FinanceTax => "FinanceTax",
        SourceCategoryFilter::JusticeAdmin => "JusticeAdmin",
        SourceCategoryFilter::HealthHospital => "HealthHospital",
        SourceCategoryFilter::Education => "Education",
        SourceCategoryFilter::PublicServices => "PublicServices",
    }
}

fn id_to_category(s: &str) -> SourceCategoryFilter {
    match s {
        "GovernmentDecrees" => SourceCategoryFilter::GovernmentDecrees,
        "FinanceTax" => SourceCategoryFilter::FinanceTax,
        "JusticeAdmin" => SourceCategoryFilter::JusticeAdmin,
        "HealthHospital" => SourceCategoryFilter::HealthHospital,
        "Education" => SourceCategoryFilter::Education,
        "PublicServices" => SourceCategoryFilter::PublicServices,
        _ => SourceCategoryFilter::All,
    }
}

