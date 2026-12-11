pub mod fetcher;
pub mod parser;
pub mod validator;

use crate::config::{
    default_crawl_sources, extra_form_sources, CRAWL_CONCURRENCY, MAX_CRAWL_DEPTH,
    MAX_PAGES_PER_SOURCE,
};
use crate::crawler::fetcher::GovFetcher;
use crate::crawler::parser::{matches_custom_condition, parse_html_links};
use crate::crawler::validator::run_pre_save_inspection;
use crate::db::Database;
use crate::models::{
    CrawlConfig, CrawlSource, CrawlStats, CrawlerEvent, DiscoveredFile, DocumentRecord, LogEntry,
    LogLevel, SourceCategoryFilter,
};
use crate::storage::{compute_sha256, save_document_file};
use chrono::Local;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinSet;

fn emit_log(
    tx: &UnboundedSender<CrawlerEvent>,
    db: Option<&Arc<Mutex<Database>>>,
    level: LogLevel,
    msg: &str,
) {
    let timestamp = Local::now().format("%H:%M:%S").to_string();
    if matches!(level, LogLevel::Success | LogLevel::Error) {
        if let Some(d) = db {
            if let Ok(guard) = d.lock() {
                let _ = guard.insert_log(level, msg);
            }
        }
    }
    let _ = tx.send(CrawlerEvent::Log(LogEntry {
        timestamp,
        level,
        message: msg.to_string(),
    }));
}

struct CrawlQueueState {
    priority_queue: VecDeque<(CrawlSource, String, usize)>,
    secondary_queue: VecDeque<(CrawlSource, String, usize)>,
    visited_pages: HashSet<String>,
    seen_file_urls: HashSet<String>,
    seen_sha256s: HashSet<String>,
    pages_per_domain: HashMap<String, usize>,
    host_failures: HashMap<String, usize>,
    dead_hosts: HashSet<String>,
    active_workers: usize,
    expanded_sources: bool,
}

fn normalize_url_for_dedup(raw: &str) -> String {
    if let Ok(mut parsed) = url::Url::parse(raw.trim()) {
        parsed.set_fragment(None);
        if parsed.scheme() == "http" {
            let _ = parsed.set_scheme("https");
        }
        return parsed.to_string();
    }
    raw.trim().to_ascii_lowercase()
}

fn collect_existing_hashes_in_dir(dir: &std::path::Path) -> HashSet<String> {
    let mut hashes = HashSet::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.is_file() {
                if let Ok(meta) = entry.metadata() {
                    if meta.len() > 0 && (meta.len() as usize) <= crate::config::MAX_FORM_FILE_BYTES {
                        if let Ok(bytes) = std::fs::read(&path) {
                            hashes.insert(compute_sha256(&bytes));
                        }
                    }
                }
            }
        }
    }
    hashes
}

struct ActiveWorkerGuard {
    state: Arc<Mutex<CrawlQueueState>>,
}

impl Drop for ActiveWorkerGuard {
    fn drop(&mut self) {
        if let Ok(mut s) = self.state.lock() {
            s.active_workers = s.active_workers.saturating_sub(1);
        }
    }
}

pub async fn run_crawl_job(
    config: CrawlConfig,
    db_path: PathBuf,
    cancel_flag: Arc<AtomicBool>,
    tx: UnboundedSender<CrawlerEvent>,
) {
    let db = match Database::open(&db_path) {
        Ok(d) => Arc::new(Mutex::new(d)),
        Err(e) => {
            emit_log(
                &tx,
                None,
                LogLevel::Error,
                &format!("Không mở được cơ sở dữ liệu SQLite: {e}"),
            );
            let _ = tx.send(CrawlerEvent::Finished {
                stopped_by_user: false,
            });
            return;
        }
    };

    let fetcher = match GovFetcher::new() {
        Ok(f) => f,
        Err(e) => {
            emit_log(&tx, Some(&db), LogLevel::Error, &e);
            let _ = tx.send(CrawlerEvent::Finished {
                stopped_by_user: false,
            });
            return;
        }
    };

    let primary_sources: Vec<_> = default_crawl_sources()
        .into_iter()
        .filter(|s| {
            config.category_filter == SourceCategoryFilter::All
                || s.filter_group == config.category_filter
        })
        .collect();

    let cond_label = if config.custom_condition.trim().is_empty() {
        "Không giới hạn".to_string()
    } else {
        config.custom_condition.trim().to_string()
    };

    emit_log(
        &tx,
        Some(&db),
        LogLevel::Info,
        &format!(
            "Bắt đầu cào song song ({} luồng) | Mục tiêu: {} biểu mẫu | Loại: [{}] | Điều kiện: [{}] | Nguồn: {}",
            CRAWL_CONCURRENCY,
            config.max_files,
            config.allowed_types.selected_labels().join(", "),
            cond_label,
            primary_sources.len()
        ),
    );
    emit_log(
        &tx,
        Some(&db),
        LogLevel::Info,
        &format!("Thư mục lưu trữ: {}", config.output_dir.display()),
    );

    let mut initial_queue = VecDeque::new();
    for src in &primary_sources {
        initial_queue.push_back((src.clone(), src.url.clone(), 0));
    }

    // Nạp trước toàn bộ URL & SHA-256 đã có trong SQLite và thư mục lưu để chống trùng tuyệt đối
    let mut preloaded_urls = HashSet::new();
    let mut preloaded_hashes = HashSet::new();
    if let Ok(guard) = db.lock() {
        if let Ok((urls, hashes)) = guard.list_all_urls_and_hashes() {
            for u in urls {
                preloaded_urls.insert(normalize_url_for_dedup(&u));
            }
            for h in hashes {
                preloaded_hashes.insert(h);
            }
        }
    }
    let out_dir_clone = config.output_dir.clone();
    if let Ok(disk_hashes) = tokio::task::spawn_blocking(move || collect_existing_hashes_in_dir(&out_dir_clone)).await {
        preloaded_hashes.extend(disk_hashes);
    }

    let state = Arc::new(Mutex::new(CrawlQueueState {
        priority_queue: initial_queue,
        secondary_queue: VecDeque::new(),
        visited_pages: HashSet::new(),
        seen_file_urls: preloaded_urls,
        seen_sha256s: preloaded_hashes,
        pages_per_domain: HashMap::new(),
        host_failures: HashMap::new(),
        dead_hosts: HashSet::new(),
        active_workers: 0,
        expanded_sources: false,
    }));

    let stats = Arc::new(Mutex::new(CrawlStats::default()));
    let config = Arc::new(config);

    let mut workers = JoinSet::new();
    for _ in 0..CRAWL_CONCURRENCY {
        let state_c = Arc::clone(&state);
        let stats_c = Arc::clone(&stats);
        let config_c = Arc::clone(&config);
        let db_c = Arc::clone(&db);
        let fetcher_c = fetcher.clone();
        let cancel_c = Arc::clone(&cancel_flag);
        let tx_c = tx.clone();

        workers.spawn(async move {
            worker_loop(
                state_c,
                stats_c,
                config_c,
                db_c,
                fetcher_c,
                cancel_c,
                tx_c,
            )
            .await;
        });
    }

    while workers.join_next().await.is_some() {}

    let final_stats = stats.lock().map(|s| s.clone()).unwrap_or_default();
    let stopped = cancel_flag.load(Ordering::Relaxed);

    if stopped {
        emit_log(
            &tx,
            Some(&db),
            LogLevel::Warn,
            &format!(
                "Đã dừng theo yêu cầu người dùng. Tải thành công: {} tệp.",
                final_stats.downloaded
            ),
        );
    } else if final_stats.downloaded < config.max_files {
        emit_log(
            &tx,
            Some(&db),
            LogLevel::Warn,
            &format!(
                "Đã quét hết các cổng .gov.vn khả dụng nhưng mới tìm được {}/{} biểu mẫu mới (bỏ qua {} tệp trùng).",
                final_stats.downloaded, config.max_files, final_stats.skipped_duplicate
            ),
        );
    } else {
        emit_log(
            &tx,
            Some(&db),
            LogLevel::Success,
            &format!(
                "Hoàn thành! Đã tải đủ {}/{} biểu mẫu điền đạt chuẩn từ nguồn chính thống.",
                final_stats.downloaded, config.max_files
            ),
        );
    }

    let _ = tx.send(CrawlerEvent::Finished {
        stopped_by_user: stopped,
    });
}

enum NextWork {
    Page(CrawlSource, String, usize, ActiveWorkerGuard),
    Wait,
    Done,
}

fn pop_next_work(
    state: &Arc<Mutex<CrawlQueueState>>,
    tx: &UnboundedSender<CrawlerEvent>,
    db: &Arc<Mutex<Database>>,
    downloaded: usize,
    max_files: usize,
) -> NextWork {
    let mut guard = match state.lock() {
        Ok(g) => g,
        Err(_) => return NextWork::Done,
    };

    loop {
        if let Some((src, url, depth)) = guard
            .priority_queue
            .pop_front()
            .or_else(|| guard.secondary_queue.pop_front())
        {
            if guard.visited_pages.contains(&url) {
                continue;
            }
            let domain_key = url::Url::parse(&url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_string))
                .unwrap_or_else(|| src.url.clone());
            if guard.dead_hosts.contains(&domain_key) {
                continue;
            }
            let count = guard.pages_per_domain.get(&domain_key).copied().unwrap_or(0);
            if count >= MAX_PAGES_PER_SOURCE {
                continue;
            }
            guard.visited_pages.insert(url.clone());
            guard.pages_per_domain.insert(domain_key, count + 1);
            guard.active_workers += 1;
            let active_guard = ActiveWorkerGuard {
                state: Arc::clone(state),
            };
            return NextWork::Page(src, url, depth, active_guard);
        }

        if !guard.expanded_sources && downloaded < max_files {
            guard.expanded_sources = true;
            let mut extra = default_crawl_sources();
            extra.extend(extra_form_sources());
            let mut added = 0usize;
            for src in extra {
                if !guard.visited_pages.contains(&src.url) {
                    guard.priority_queue.push_back((src.clone(), src.url, 0));
                    added += 1;
                }
            }
            if added > 0 {
                drop(guard);
                emit_log(
                    tx,
                    Some(db),
                    LogLevel::Info,
                    &format!(
                        "Tự động mở rộng thêm {added} cổng biểu mẫu .gov.vn để cào đủ {max_files} tệp..."
                    ),
                );
                return NextWork::Wait;
            }
            return NextWork::Wait;
        }

        if guard.active_workers == 0 {
            return NextWork::Done;
        }

        return NextWork::Wait;
    }
}

async fn worker_loop(
    state: Arc<Mutex<CrawlQueueState>>,
    stats: Arc<Mutex<CrawlStats>>,
    config: Arc<CrawlConfig>,
    db: Arc<Mutex<Database>>,
    fetcher: GovFetcher,
    cancel_flag: Arc<AtomicBool>,
    tx: UnboundedSender<CrawlerEvent>,
) {
    loop {
        if cancel_flag.load(Ordering::Relaxed) {
            break;
        }
        let downloaded_now = stats.lock().map(|s| s.downloaded).unwrap_or(0);
        if downloaded_now >= config.max_files {
            break;
        }

        let (source, page_url, depth, _active_guard) =
            match pop_next_work(&state, &tx, &db, downloaded_now, config.max_files) {
                NextWork::Page(src, url, d, g) => (src, url, d, g),
                NextWork::Wait => {
                    tokio::time::sleep(Duration::from_millis(60)).await;
                    continue;
                }
                NextWork::Done => break,
            };

        if let Ok(mut s) = stats.lock() {
            s.pages_scanned += 1;
            let _ = tx.send(CrawlerEvent::Stats(s.clone()));
        }

        if depth == 0 {
            emit_log(
                &tx,
                Some(&db),
                LogLevel::Info,
                &format!("Đang kết nối nguồn: {} ({})", source.name, source.url),
            );
        }

        let (html, final_url) = match fetcher.fetch_html(&page_url).await {
            Ok(res) => res,
            Err(e) => {
                if e.starts_with("Lỗi kết nối") {
                    if let Ok(parsed_u) = url::Url::parse(&page_url) {
                        if let Some(host) = parsed_u.host_str() {
                            let host_str = host.to_string();
                            let became_dead = state
                                .lock()
                                .map(|mut st| {
                                    let entry = st.host_failures.entry(host_str.clone()).or_insert(0);
                                    *entry += 1;
                                    if *entry >= 2 && st.dead_hosts.insert(host_str.clone()) {
                                        true
                                    } else {
                                        false
                                    }
                                })
                                .unwrap_or(false);
                            if became_dead {
                                emit_log(
                                    &tx,
                                    Some(&db),
                                    LogLevel::Warn,
                                    &format!(
                                        "Bỏ qua cổng {host_str} (không kết nối được/timeout) để tăng tốc cào."
                                    ),
                                );
                            }
                        }
                    }
                } else {
                    emit_log(&tx, Some(&db), LogLevel::Warn, &e);
                }
                continue;
            }
        };

        let parsed = parse_html_links(&html, &final_url, &source);

        if depth < MAX_CRAWL_DEPTH {
            if let Ok(mut st) = state.lock() {
                for sub in parsed.subpages {
                    if !st.visited_pages.contains(&sub) {
                        st.priority_queue.push_front((source.clone(), sub, depth + 1));
                    }
                }
                for sub in parsed.secondary_subpages {
                    if !st.visited_pages.contains(&sub) {
                        st.secondary_queue.push_back((source.clone(), sub, depth + 1));
                    }
                }
            }
        }

        // Lọc ứng viên tải xuống (khớp loại file, điều kiện người dùng & loại trùng URL O(1) trong bộ nhớ)
        let mut candidates: Vec<DiscoveredFile> = Vec::new();
        for file_info in parsed.files {
            if !config.allowed_types.allows(&file_info.file_ext) {
                continue;
            }
            if !matches_custom_condition(&file_info, &config.custom_condition) {
                continue;
            }
            let norm_url = normalize_url_for_dedup(&file_info.url);
            let is_new = state
                .lock()
                .map(|mut st| st.seen_file_urls.insert(norm_url))
                .unwrap_or(false);
            if !is_new {
                if let Ok(mut s) = stats.lock() {
                    s.skipped_duplicate += 1;
                    let _ = tx.send(CrawlerEvent::Stats(s.clone()));
                }
                continue;
            }
            candidates.push(file_info);
        }

        if candidates.is_empty() {
            continue;
        }

        emit_log(
            &tx,
            Some(&db),
            LogLevel::Info,
            &format!(
                "Tìm thấy {} biểu mẫu mới tại {}",
                candidates.len(),
                final_url
            ),
        );

        // Tải song song tối đa 16 tệp cùng lúc trên trang hiện tại
        for chunk in candidates.chunks(16) {
            if cancel_flag.load(Ordering::Relaxed)
                || stats.lock().map(|s| s.downloaded).unwrap_or(0) >= config.max_files
            {
                break;
            }

            let mut dl_set = JoinSet::new();
            for file_info in chunk.iter().cloned() {
                let f = fetcher.clone();
                dl_set.spawn(async move {
                    let res = f.download_file_bytes(&file_info.url).await;
                    (file_info, res)
                });
            }

            while let Some(joined) = dl_set.join_next().await {
                if cancel_flag.load(Ordering::Relaxed)
                    || stats.lock().map(|s| s.downloaded).unwrap_or(0) >= config.max_files
                {
                    dl_set.abort_all();
                    break;
                }

                let (file_info, res) = match joined {
                    Ok(v) => v,
                    Err(_) => continue,
                };

                let bytes = match res {
                    Ok(b) => b,
                    Err(e) => {
                        if let Ok(mut s) = stats.lock() {
                            s.failed += 1;
                            let _ = tx.send(CrawlerEvent::Stats(s.clone()));
                        }
                        emit_log(&tx, Some(&db), LogLevel::Warn, &e);
                        continue;
                    }
                };

                let sha256 = compute_sha256(&bytes);
                let is_dup_hash = state
                    .lock()
                    .map(|mut st| !st.seen_sha256s.insert(sha256.clone()))
                    .unwrap_or(false);
                if is_dup_hash {
                    if let Ok(mut s) = stats.lock() {
                        s.skipped_duplicate += 1;
                        let _ = tx.send(CrawlerEvent::Stats(s.clone()));
                    }
                    continue;
                }

                let report = run_pre_save_inspection(&file_info, &bytes, &sha256, false);
                if !report.passed {
                    if let Ok(mut s) = stats.lock() {
                        if is_dup_hash {
                            s.skipped_duplicate += 1;
                        } else {
                            s.rejected_invalid += 1;
                        }
                        let _ = tx.send(CrawlerEvent::Stats(s.clone()));
                    }
                    if !is_dup_hash {
                        let failed_details: Vec<String> = report
                            .steps
                            .iter()
                            .filter(|s| !s.passed)
                            .map(|s| format!("[{}] {}", s.step_name, s.detail))
                            .collect();
                        let reason = if failed_details.is_empty() {
                            report
                                .failure_reason
                                .clone()
                                .unwrap_or_else(|| "Không đạt kiểm định".to_string())
                        } else {
                            failed_details.join("; ")
                        };
                        emit_log(
                            &tx,
                            Some(&db),
                            LogLevel::Warn,
                            &format!("TỪ CHỐI [{}]: {}", file_info.url, reason),
                        );
                    }
                    continue;
                }

                // Kiểm tra lại giới hạn trước khi ghi xuống đĩa để không vượt max_files
                let can_save = stats
                    .lock()
                    .map(|s| s.downloaded < config.max_files)
                    .unwrap_or(false);
                if !can_save {
                    dl_set.abort_all();
                    break;
                }

                let (saved_name, saved_path) =
                    match save_document_file(&config.output_dir, &file_info, &bytes) {
                        Ok(res) => res,
                        Err(e) => {
                            if let Ok(mut s) = stats.lock() {
                                s.failed += 1;
                                let _ = tx.send(CrawlerEvent::Stats(s.clone()));
                            }
                            emit_log(
                                &tx,
                                Some(&db),
                                LogLevel::Error,
                                &format!("Lỗi lưu tệp {}: {e}", file_info.url),
                            );
                            continue;
                        }
                    };

                let record = DocumentRecord {
                    id: 0,
                    title: file_info.title.clone(),
                    url: file_info.url.clone(),
                    source_domain: file_info.source_domain.clone(),
                    ministry: file_info.ministry.clone(),
                    category: file_info.category.clone(),
                    decree_number: file_info
                        .decree_number
                        .clone()
                        .unwrap_or_else(|| "Chung".to_string()),
                    file_name: saved_name.clone(),
                    file_ext: file_info.file_ext.clone(),
                    file_path: saved_path.to_string_lossy().to_string(),
                    sha256,
                    file_size: bytes.len() as i64,
                    inspection_status: report.summary.clone(),
                    crawled_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                };

                let insert_res = db.lock().map(|d| d.insert_document(&record));
                match insert_res {
                    Ok(Ok(row_id)) => {
                        let mut saved_rec = record;
                        saved_rec.id = row_id;
                        let current_dl = if let Ok(mut s) = stats.lock() {
                            s.downloaded += 1;
                            let dl = s.downloaded;
                            let _ = tx.send(CrawlerEvent::Stats(s.clone()));
                            dl
                        } else {
                            0
                        };
                        emit_log(
                            &tx,
                            Some(&db),
                            LogLevel::Success,
                            &format!(
                                "[{}/{}] {} | {} -> {}",
                                current_dl,
                                config.max_files,
                                saved_rec.inspection_status,
                                saved_rec.ministry,
                                saved_rec.file_name,
                            ),
                        );
                        let _ = tx.send(CrawlerEvent::DocumentSaved(saved_rec));
                    }
                    Ok(Err(e)) => {
                        if let Ok(mut s) = stats.lock() {
                            s.failed += 1;
                            let _ = tx.send(CrawlerEvent::Stats(s.clone()));
                        }
                        emit_log(&tx, Some(&db), LogLevel::Error, &format!("Lỗi SQLite: {e}"));
                    }
                    Err(_) => {}
                }
            }
        }
    }
}
