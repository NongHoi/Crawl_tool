use crate::storage::{compute_sha256, sanitize_windows_name};
use flate2::read::{DeflateDecoder, ZlibDecoder};
use regex::Regex;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use zip::ZipArchive;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DocPriorityCategory {
    BieuMauMauDon = 1,
    ThongTu = 2,
    ThongBao = 3,
    CongVan = 4,
    QuyetDinh = 5,
    NghiDinhNghiQuyet = 6,
    ChiThiCongDien = 7,
    BaoCaoKeHoach = 8,
    Khac = 9,
}

impl DocPriorityCategory {
    pub fn folder_name(&self) -> &'static str {
        match self {
            DocPriorityCategory::BieuMauMauDon => "01_BieuMau_MauDon_VN",
            DocPriorityCategory::ThongTu => "02_ThongTu",
            DocPriorityCategory::ThongBao => "03_ThongBao",
            DocPriorityCategory::CongVan => "04_CongVan",
            DocPriorityCategory::QuyetDinh => "05_QuyetDinh",
            DocPriorityCategory::NghiDinhNghiQuyet => "06_NghiDinh_NghiQuyet",
            DocPriorityCategory::ChiThiCongDien => "07_ChiThi_CongDien",
            DocPriorityCategory::BaoCaoKeHoach => "08_BaoCao_KeHoach_HuongDan",
            DocPriorityCategory::Khac => "09_TaiLieuKhac",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            DocPriorityCategory::BieuMauMauDon => "Văn bản mẫu VN / Biểu mẫu",
            DocPriorityCategory::ThongTu => "Thông tư",
            DocPriorityCategory::ThongBao => "Thông báo",
            DocPriorityCategory::CongVan => "Công văn",
            DocPriorityCategory::QuyetDinh => "Quyết định",
            DocPriorityCategory::NghiDinhNghiQuyet => "Nghị định / Nghị quyết",
            DocPriorityCategory::ChiThiCongDien => "Chỉ thị / Công điện",
            DocPriorityCategory::BaoCaoKeHoach => "Báo cáo / Kế hoạch / Hướng dẫn",
            DocPriorityCategory::Khac => "Tài liệu khác",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConvertedFileItem {
    pub order: usize,
    pub category_label: String,
    pub category_folder: String,
    pub doc_number: String,
    pub release_date: String,
    pub source_name: String,
    pub output_name: String,
    pub output_path: String,
    pub char_count: usize,
}

#[derive(Debug, Clone)]
pub struct ConvertSummary {
    pub master_dir: String,
    pub total_converted: usize,
    pub skipped_existing: usize,
    pub category_counts: Vec<(String, usize)>,
    pub items: Vec<ConvertedFileItem>,
}

fn vn_date_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)ngày\s+([0-3]?\d)\s+tháng\s+([01]?\d)\s+năm\s+((?:19|20)\d{2})")
            .expect("valid vn date regex")
    })
}

fn slash_date_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\b([0-3]?\d)[/\-]([01]?\d)[/\-]((?:19|20)\d{2})\b")
            .expect("valid slash date regex")
    })
}

fn year_only_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)(?:năm\s+|/)((?:19|20)\d{2})\b").expect("valid year regex"))
}

fn doc_number_full_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(Thông\s*tư(?:\s*liên\s*tịch)?|Thông\s*báo|Công\s*văn|Quyết\s*định|Nghị\s*định|Nghị\s*quyết|Chỉ\s*thị|Công\s*điện|Mẫu(?:\s*số)?)\s*(?:số\s*[:：]?\s*)?([0-9]{1,5}(?:/[0-9]{4})?(?:/[A-ZĐa-zđ0-9\-]+)?)",
        )
        .expect("valid doc number full regex")
    })
}

fn doc_number_so_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)Số\s*[:：]\s*([0-9]{1,5}/[0-9]{4}/[A-ZĐa-zđ0-9\-]+|[0-9]{1,5}/(?:TT|TB|CV|QĐ|QD|NĐ|ND|NQ|CT|CĐ|CD)-[A-ZĐa-zđ0-9\-]+)",
        )
        .expect("valid doc number so regex")
    })
}

fn doc_number_code_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"\b([0-9]{1,5}/[0-9]{4}/(?:TT|TTLT|TB|CV|QĐ|QD|NĐ|ND|NQ|CT|CĐ|CD)-[A-ZĐa-zđ0-9\-]+|[0-9]{1,5}/(?:TT|TB|CV|QĐ|QD|CĐ|CD)-[A-ZĐa-zđ0-9\-]+)\b",
        )
        .expect("valid doc number code regex")
    })
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn convert_and_sort_folder(source_dir: &Path) -> Result<ConvertSummary, String> {
    convert_and_sort_folder_with_progress(source_dir, |_, _, _| {})
}

pub fn convert_and_sort_folder_with_progress<F>(
    source_dir: &Path,
    mut on_progress: F,
) -> Result<ConvertSummary, String>
where
    F: FnMut(usize, usize, &str),
{
    if !source_dir.exists() || !source_dir.is_dir() {
        return Err(format!(
            "Thư mục nguồn không tồn tại: {}",
            source_dir.display()
        ));
    }

    let mut source_files = Vec::new();
    collect_convertible_files(source_dir, &mut source_files);

    if source_files.is_empty() {
        return Err(
            "Không tìm thấy tệp nào (.docx, .doc, .xlsx, .xls, .pdf, .txt) trong thư mục đã chọn."
                .to_string(),
        );
    }

    let master_dir = source_dir.join("TongHop_TXT_DaSapXep");
    fs::create_dir_all(&master_dir)
        .map_err(|e| format!("Không tạo được folder tổng {}: {e}", master_dir.display()))?;

    let manifest_path = master_dir.join(".converted_manifest.tsv");
    let mut converted_hashes = HashSet::new();
    let mut converted_paths = HashSet::new();
    let mut existing_manifest_lines: Vec<String> = Vec::new();
    if let Ok(raw_manifest) = fs::read_to_string(&manifest_path) {
        for line in raw_manifest.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            existing_manifest_lines.push(trimmed.to_string());
            let mut parts = trimmed.split('\t');
            if let Some(hash) = parts.next() {
                converted_hashes.insert(hash.to_string());
            }
            if let Some(src_p) = parts.next() {
                converted_paths.insert(src_p.to_string());
            }
        }
    }

    let mut new_files: Vec<(PathBuf, String)> = Vec::new();
    let mut skipped_existing = 0usize;
    for path in source_files {
        let path_str = path.to_string_lossy().to_string();
        if converted_paths.contains(&path_str) {
            skipped_existing += 1;
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let sha256 = compute_sha256(&bytes);
        if converted_hashes.contains(&sha256) {
            skipped_existing += 1;
            continue;
        }
        converted_hashes.insert(sha256.clone());
        new_files.push((path, sha256));
    }

    if new_files.is_empty() {
        on_progress(1, 1, "Không có tệp mới cần chuyển");
        return Ok(ConvertSummary {
            master_dir: master_dir.to_string_lossy().to_string(),
            total_converted: 0,
            skipped_existing,
            category_counts: Vec::new(),
            items: Vec::new(),
        });
    }

    let total_files = new_files.len();
    on_progress(0, total_files, "Đang quét danh sách tệp mới...");

    struct DraftItem {
        src_path: PathBuf,
        sha256: String,
        src_name: String,
        category: DocPriorityCategory,
        doc_number: String,
        date_sort_key: String,
        release_date: String,
        content: String,
    }

    let mut drafts = Vec::with_capacity(total_files);
    for (idx, (path, sha256)) in new_files.into_iter().enumerate() {
        let src_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("tai_lieu")
            .to_string();
        on_progress(idx, total_files, &src_name);

        let content = extract_text_from_file(&path);
        let category = classify_document_by_content(&content, &src_name);
        let doc_number = extract_document_number(&content, &src_name, category);
        let (date_sort_key, release_date) = extract_release_date(&content, &src_name);

        drafts.push(DraftItem {
            src_path: path,
            sha256,
            src_name,
            category,
            doc_number,
            date_sort_key,
            release_date,
            content,
        });
        on_progress(idx + 1, total_files, "Đang sắp xếp & xuất TXT...");
    }

    // Sắp xếp các tệp mới theo:
    // 1. Thứ tự ưu tiên phân loại (Văn bản mẫu VN -> Thông tư -> Thông báo -> Công văn -> ...)
    // 2. Ngày phát hành mới nhất đến cũ nhất
    // 3. Số hiệu văn bản
    // 4. Tên tệp gốc
    drafts.sort_by(|a, b| {
        a.category
            .cmp(&b.category)
            .then_with(|| b.date_sort_key.cmp(&a.date_sort_key))
            .then_with(|| a.doc_number.cmp(&b.doc_number))
            .then_with(|| a.src_name.to_lowercase().cmp(&b.src_name.to_lowercase()))
    });

    let base_order = existing_manifest_lines.len();
    let mut counts_map: BTreeMap<(u8, String), usize> = BTreeMap::new();
    let mut items = Vec::with_capacity(drafts.len());
    let mut new_index_lines = String::new();

    for (idx, d) in drafts.into_iter().enumerate() {
        let order = base_order + idx + 1;
        let cat_folder = d.category.folder_name();
        let (target_dir, rel_folder) = if d.doc_number != "Không rõ số hiệu" {
            let sub = sanitize_windows_name(&d.doc_number, 55);
            (
                master_dir.join(cat_folder).join(&sub),
                format!("{}/{}", cat_folder, sub),
            )
        } else {
            (master_dir.join(cat_folder), cat_folder.to_string())
        };
        fs::create_dir_all(&target_dir).map_err(|e| {
            format!(
                "Không tạo được thư mục phân loại {}: {e}",
                target_dir.display()
            )
        })?;

        let stem = Path::new(&d.src_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("tai_lieu");
        let safe_stem = sanitize_windows_name(stem, 60);
        let date_tag = if d.date_sort_key == "0000-00-00" {
            "KhongRoNgay".to_string()
        } else {
            d.date_sort_key.clone()
        };
        let output_name = format!("[{:03}]_[{}]_{}.txt", order, date_tag, safe_stem);
        let output_path = target_dir.join(&output_name);

        let body_text = if d.content.trim().is_empty() {
            "(Tệp gốc không chứa lớp văn bản thuần hoặc là bản scan ảnh)".to_string()
        } else {
            d.content
        };

        let mut full_txt = String::with_capacity(body_text.len() + 2);
        full_txt.push_str(&body_text);
        full_txt.push('\n');

        fs::write(&output_path, full_txt.as_bytes())
            .map_err(|e| format!("Lỗi ghi tệp {}: {e}", output_path.display()))?;

        existing_manifest_lines.push(format!(
            "{}\t{}\t{}/{}",
            d.sha256,
            d.src_path.to_string_lossy(),
            rel_folder,
            output_name
        ));

        *counts_map
            .entry((d.category as u8, d.category.label().to_string()))
            .or_insert(0) += 1;

        new_index_lines.push_str(&format!(
            "#{:03} | [{}] | {} | Ngày: {} | {} -> {}/{}\r\n",
            order,
            d.category.label(),
            d.doc_number,
            d.release_date,
            d.src_name,
            rel_folder,
            output_name
        ));

        items.push(ConvertedFileItem {
            order,
            category_label: d.category.label().to_string(),
            category_folder: rel_folder,
            doc_number: d.doc_number,
            release_date: d.release_date,
            source_name: d.src_name,
            output_name,
            output_path: output_path.to_string_lossy().to_string(),
            char_count: body_text.chars().count(),
        });
    }

    let _ = fs::write(&manifest_path, existing_manifest_lines.join("\n"));

    let index_path = master_dir.join("_DANH_MUC_SAP_XEP.txt");
    let mut existing_index = fs::read_to_string(&index_path).unwrap_or_else(|_| {
        "========================================================================\r\nDANH MỤC TÀI LIỆU ĐÃ CHUYỂN SANG TXT & SẮP XẾP THEO THỨ TỰ ƯU TIÊN\r\n========================================================================\r\n\r\n".to_string()
    });
    existing_index.push_str(&new_index_lines);
    let _ = fs::write(&index_path, existing_index.as_bytes());

    let category_counts = counts_map
        .into_iter()
        .map(|((_, label), count)| (label, count))
        .collect();

    Ok(ConvertSummary {
        master_dir: master_dir.to_string_lossy().to_string(),
        total_converted: items.len(),
        skipped_existing,
        category_counts,
        items,
    })
}

fn collect_convertible_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            if name.starts_with("TongHop_TXT_DaSapXep") {
                continue;
            }
            collect_convertible_files(&path, out);
        } else if path.is_file() {
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(
                ext.as_str(),
                "docx" | "doc" | "xlsx" | "xls" | "pdf" | "txt"
            ) {
                out.push(path);
            }
        }
    }
}

/// Phân loại tài liệu theo thứ tự ưu tiên dựa trên nội dung bên trong tệp trước, sau đó mới xét tên tệp.
pub fn classify_document_by_content(content: &str, filename: &str) -> DocPriorityCategory {
    let head: String = content.chars().take(4500).collect();
    let head_lower = head.to_lowercase();
    let full_lower = content.to_lowercase();
    let name_lower = filename.to_lowercase();

    // 1. Kiểm tra nội dung trước: Văn bản mẫu VN / Biểu mẫu / Tờ khai / Đơn đề nghị
    let form_content_cues = [
        "tờ khai",
        "mẫu đơn",
        "biểu mẫu",
        "đơn đề nghị",
        "đơn xin",
        "giấy đề nghị",
        "giấy đăng ký",
        "giấy xác nhận",
        "giấy ủy quyền",
        "phiếu đăng ký",
        "phiếu khai",
        "phiếu đề nghị",
        "bản khai",
        "bản cam kết",
    ];
    let has_form_in_content = form_content_cues.iter().any(|kw| head_lower.contains(kw))
        || ((full_lower.contains("...") || full_lower.contains('\u{2026}') || full_lower.contains("___") || full_lower.contains('☐'))
            && (head_lower.contains("kính gửi") || head_lower.contains("họ và tên") || head_lower.contains("mẫu số")));

    // Kiểm tra các loại văn bản hành chính cụ thể trong nội dung
    let has_thong_tu = head_lower.contains("thông tư") && !head_lower.contains("kèm theo thông tư");
    let has_thong_bao = head_lower.contains("thông báo") && !head_lower.contains("kèm theo thông báo");
    let has_cong_van = head_lower.contains("công văn") || head_lower.contains("v/v ");
    let has_quyet_dinh = head_lower.contains("quyết định") && !head_lower.contains("kèm theo quyết định");
    let has_nghi_dinh = head_lower.contains("nghị định") || head_lower.contains("nghị quyết");
    let has_chi_thi = head_lower.contains("chỉ thị") || head_lower.contains("công điện");

    if has_form_in_content
        && !has_thong_tu
        && !has_nghi_dinh
        && !has_quyet_dinh
    {
        return DocPriorityCategory::BieuMauMauDon;
    }
    if has_thong_tu {
        return DocPriorityCategory::ThongTu;
    }
    if has_thong_bao {
        return DocPriorityCategory::ThongBao;
    }
    if has_cong_van {
        return DocPriorityCategory::CongVan;
    }
    if has_quyet_dinh {
        return DocPriorityCategory::QuyetDinh;
    }
    if has_nghi_dinh {
        return DocPriorityCategory::NghiDinhNghiQuyet;
    }
    if has_chi_thi {
        return DocPriorityCategory::ChiThiCongDien;
    }
    if has_form_in_content {
        return DocPriorityCategory::BieuMauMauDon;
    }
    if head_lower.contains("báo cáo")
        || head_lower.contains("kế hoạch")
        || head_lower.contains("hướng dẫn")
    {
        return DocPriorityCategory::BaoCaoKeHoach;
    }

    // 2. Fallback theo tên tệp nếu nội dung ít/scan
    if form_content_cues.iter().any(|kw| name_lower.contains(kw))
        || name_lower.contains("mau-")
        || name_lower.contains("mau_")
        || name_lower.contains("bieu-mau")
        || name_lower.contains("to-khai")
        || name_lower.contains("phieu")
    {
        return DocPriorityCategory::BieuMauMauDon;
    }
    if name_lower.contains("thông tư") || name_lower.contains("thong-tu") || name_lower.contains("tt-") {
        return DocPriorityCategory::ThongTu;
    }
    if name_lower.contains("thông báo") || name_lower.contains("thong-bao") || name_lower.contains("tb-") {
        return DocPriorityCategory::ThongBao;
    }
    if name_lower.contains("công văn") || name_lower.contains("cong-van") || name_lower.contains("cv-") {
        return DocPriorityCategory::CongVan;
    }
    if name_lower.contains("quyết định") || name_lower.contains("quyet-dinh") || name_lower.contains("qd-") {
        return DocPriorityCategory::QuyetDinh;
    }
    if name_lower.contains("nghị định") || name_lower.contains("nd-cp") || name_lower.contains("nghị quyết") {
        return DocPriorityCategory::NghiDinhNghiQuyet;
    }
    if name_lower.contains("chỉ thị") || name_lower.contains("công điện") {
        return DocPriorityCategory::ChiThiCongDien;
    }
    if name_lower.contains("báo cáo") || name_lower.contains("kế hoạch") || name_lower.contains("hướng dẫn") {
        return DocPriorityCategory::BaoCaoKeHoach;
    }

    DocPriorityCategory::Khac
}

/// Trích xuất ngày tháng năm phát hành từ nội dung (ưu tiên) hoặc tên tệp.
pub fn extract_release_date(content: &str, filename: &str) -> (String, String) {
    for source in [content, filename] {
        if let Some(caps) = vn_date_regex().captures(source) {
            if let (Some(d), Some(m), Some(y)) = (
                caps.get(1).and_then(|x| x.as_str().parse::<u32>().ok()),
                caps.get(2).and_then(|x| x.as_str().parse::<u32>().ok()),
                caps.get(3).and_then(|x| x.as_str().parse::<u32>().ok()),
            ) {
                if (1..=31).contains(&d) && (1..=12).contains(&m) {
                    return (
                        format!("{:04}-{:02}-{:02}", y, m, d),
                        format!("{:02}/{:02}/{:04}", d, m, y),
                    );
                }
            }
        }
        if let Some(caps) = slash_date_regex().captures(source) {
            if let (Some(d), Some(m), Some(y)) = (
                caps.get(1).and_then(|x| x.as_str().parse::<u32>().ok()),
                caps.get(2).and_then(|x| x.as_str().parse::<u32>().ok()),
                caps.get(3).and_then(|x| x.as_str().parse::<u32>().ok()),
            ) {
                if (1..=31).contains(&d) && (1..=12).contains(&m) {
                    return (
                        format!("{:04}-{:02}-{:02}", y, m, d),
                        format!("{:02}/{:02}/{:04}", d, m, y),
                    );
                }
            }
        }
    }

    for source in [content, filename] {
        if let Some(caps) = year_only_regex().captures(source) {
            if let Some(y) = caps.get(1).and_then(|x| x.as_str().parse::<u32>().ok()) {
                return (format!("{:04}-00-00", y), format!("Năm {:04}", y));
            }
        }
    }

    ("0000-00-00".to_string(), "Không rõ ngày".to_string())
}

/// Trích xuất số hiệu cụ thể (VD: Thông tư số 80/2021/TT-BTC, Công văn số 1234/CV-VPCP, Mẫu số 01/GTGT).
pub fn extract_document_number(
    content: &str,
    filename: &str,
    category: DocPriorityCategory,
) -> String {
    let head: String = content.chars().take(5000).collect();

    for source in [head.as_str(), filename] {
        if let Some(caps) = doc_number_full_regex().captures(source) {
            let kind = caps.get(1).map(|m| m.as_str()).unwrap_or("").trim();
            let num = caps.get(2).map(|m| m.as_str()).unwrap_or("").trim();
            if !kind.is_empty() && !num.is_empty() {
                let kind_norm = normalize_doc_kind(kind);
                return format!("{} số {}", kind_norm, num.to_uppercase());
            }
        }
        if let Some(caps) = doc_number_so_regex().captures(source) {
            if let Some(code) = caps.get(1).map(|m| m.as_str().trim()) {
                return format_code_with_category(&code.to_uppercase(), category);
            }
        }
        if let Some(caps) = doc_number_code_regex().captures(source) {
            if let Some(code) = caps.get(1).map(|m| m.as_str().trim()) {
                return format_code_with_category(&code.to_uppercase(), category);
            }
        }
    }

    "Không rõ số hiệu".to_string()
}

fn normalize_doc_kind(raw: &str) -> &'static str {
    let lower = raw.to_lowercase();
    if lower.contains("thông tư liên tịch") {
        "Thông tư liên tịch"
    } else if lower.contains("thông tư") {
        "Thông tư"
    } else if lower.contains("thông báo") {
        "Thông báo"
    } else if lower.contains("công văn") {
        "Công văn"
    } else if lower.contains("quyết định") {
        "Quyết định"
    } else if lower.contains("nghị định") {
        "Nghị định"
    } else if lower.contains("nghị quyết") {
        "Nghị quyết"
    } else if lower.contains("chỉ thị") {
        "Chỉ thị"
    } else if lower.contains("công điện") {
        "Công điện"
    } else if lower.contains("mẫu") {
        "Mẫu"
    } else {
        "Văn bản"
    }
}

fn format_code_with_category(code: &str, category: DocPriorityCategory) -> String {
    let upper = code.to_uppercase();
    if upper.contains("TTLT") {
        format!("Thông tư liên tịch số {}", code)
    } else if upper.contains("/TT-") || upper.contains("-TT") {
        format!("Thông tư số {}", code)
    } else if upper.contains("/TB-") || upper.contains("-TB") {
        format!("Thông báo số {}", code)
    } else if upper.contains("/CV-") || upper.contains("-CV") {
        format!("Công văn số {}", code)
    } else if upper.contains("/QĐ-") || upper.contains("/QD-") {
        format!("Quyết định số {}", code)
    } else if upper.contains("NĐ-CP") || upper.contains("ND-CP") {
        format!("Nghị định số {}", code)
    } else if upper.contains("NQ-") {
        format!("Nghị quyết số {}", code)
    } else if upper.contains("CT-") {
        format!("Chỉ thị số {}", code)
    } else if upper.contains("CĐ-") || upper.contains("CD-") {
        format!("Công điện số {}", code)
    } else {
        match category {
            DocPriorityCategory::ThongTu => format!("Thông tư số {}", code),
            DocPriorityCategory::ThongBao => format!("Thông báo số {}", code),
            DocPriorityCategory::CongVan => format!("Công văn số {}", code),
            DocPriorityCategory::QuyetDinh => format!("Quyết định số {}", code),
            _ => format!("Số {}", code),
        }
    }
}

pub fn extract_text_from_file(path: &Path) -> String {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let Ok(bytes) = fs::read(path) else {
        return String::new();
    };

    match ext.as_str() {
        "txt" => String::from_utf8_lossy(&bytes).into_owned(),
        "docx" => extract_docx_text(&bytes),
        "xlsx" => extract_xlsx_text(&bytes),
        "pdf" => extract_pdf_text(&bytes),
        "doc" | "xls" => extract_ole2_text(&bytes),
        _ => String::new(),
    }
}

fn extract_docx_text(bytes: &[u8]) -> String {
    let Ok(mut archive) = ZipArchive::new(Cursor::new(bytes)) else {
        return String::new();
    };
    let mut parts = Vec::new();
    for entry_name in ["word/header1.xml", "word/document.xml", "word/footer1.xml"] {
        if let Ok(mut f) = archive.by_name(entry_name) {
            let mut xml = String::new();
            if f.read_to_string(&mut xml).is_ok() {
                let text = extract_word_xml_text(&xml);
                if !text.trim().is_empty() {
                    parts.push(text);
                }
            }
        }
    }
    parts.join("\n\n")
}

fn extract_word_xml_text(xml: &str) -> String {
    let with_breaks = xml
        .replace("</w:p>", "\n")
        .replace("</w:tr>", "\n")
        .replace("</w:tc>", "\t")
        .replace("<w:tab/>", "\t")
        .replace("<w:br/>", "\n");

    let raw = strip_xml_tags(&with_breaks);
    let decoded = decode_xml_entities(&raw);
    clean_extracted_lines(&decoded)
}

fn extract_xlsx_text(bytes: &[u8]) -> String {
    let Ok(mut archive) = ZipArchive::new(Cursor::new(bytes)) else {
        return String::new();
    };

    let mut shared_strings = Vec::new();
    if let Ok(mut f) = archive.by_name("xl/sharedStrings.xml") {
        let mut xml = String::new();
        if f.read_to_string(&mut xml).is_ok() {
            for si in xml.split("<si>").skip(1) {
                let end = si.find("</si>").unwrap_or(si.len());
                let text = decode_xml_entities(&strip_xml_tags(&si[..end]));
                shared_strings.push(text.trim().to_string());
            }
        }
    }

    let mut sheet_names: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        if let Ok(f) = archive.by_index(i) {
            let name = f.name().to_string();
            if name.starts_with("xl/worksheets/sheet") && name.ends_with(".xml") {
                sheet_names.push(name);
            }
        }
    }
    sheet_names.sort();

    let mut out = String::new();
    for sheet in sheet_names {
        let Ok(mut f) = archive.by_name(&sheet) else {
            continue;
        };
        let mut xml = String::new();
        if f.read_to_string(&mut xml).is_err() {
            continue;
        }
        for row in xml.split("<row ").skip(1) {
            let row_end = row.find("</row>").unwrap_or(row.len());
            let row_slice = &row[..row_end];
            let mut cells = Vec::new();
            for cell in row_slice.split("<c ").skip(1) {
                let cell_end = cell.find("</c>").unwrap_or(cell.len());
                let cell_slice = &cell[..cell_end];
                let is_shared = cell_slice.contains("t=\"s\"");
                if let Some(v_start) = cell_slice.find("<v>") {
                    let after = &cell_slice[v_start + 3..];
                    if let Some(v_end) = after.find("</v>") {
                        let val = after[..v_end].trim();
                        if is_shared {
                            if let Ok(idx) = val.parse::<usize>() {
                                if let Some(s) = shared_strings.get(idx) {
                                    if !s.is_empty() {
                                        cells.push(s.clone());
                                    }
                                }
                            }
                        } else if !val.is_empty() {
                            cells.push(val.to_string());
                        }
                    }
                } else if cell_slice.contains("<is>") {
                    let text = decode_xml_entities(&strip_xml_tags(cell_slice));
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        cells.push(trimmed.to_string());
                    }
                }
            }
            if !cells.is_empty() {
                out.push_str(&cells.join(" | "));
                out.push('\n');
            }
        }
    }
    clean_extracted_lines(&out)
}

fn extract_pdf_text(bytes: &[u8]) -> String {
    let mut collected = String::new();
    let mut pos = 0usize;

    while let Some(rel_start) = find_bytes(&bytes[pos..], b"stream") {
        let stream_kw = pos + rel_start;
        let mut data_start = stream_kw + 6;
        if bytes.get(data_start) == Some(&b'\r') {
            data_start += 1;
        }
        if bytes.get(data_start) == Some(&b'\n') {
            data_start += 1;
        } else {
            pos = data_start;
            continue;
        }

        let Some(rel_end) = find_bytes(&bytes[data_start..], b"endstream") else {
            break;
        };
        let data_end = data_start + rel_end;
        let raw_stream = &bytes[data_start..data_end];

        let mut decompressed = Vec::new();
        let ok = ZlibDecoder::new(raw_stream)
            .read_to_end(&mut decompressed)
            .is_ok()
            || {
                decompressed.clear();
                DeflateDecoder::new(raw_stream)
                    .read_to_end(&mut decompressed)
                    .is_ok()
            };

        let target = if ok && !decompressed.is_empty() {
            &decompressed[..]
        } else {
            raw_stream
        };

        let text_chunk = parse_pdf_text_operators(target);
        if !text_chunk.trim().is_empty() {
            collected.push_str(&text_chunk);
            collected.push('\n');
        }

        pos = data_end + 9;
    }

    if collected.trim().is_empty() {
        // Fallback: trích chuỗi chữ có nghĩa nếu PDF không dùng stream chuẩn
        collected = extract_printable_utf8_runs(bytes);
    }

    clean_extracted_lines(&collected)
}

fn parse_pdf_text_operators(data: &[u8]) -> String {
    let mut out = String::new();
    let mut i = 0usize;
    let mut in_parens = false;
    let mut current = Vec::new();

    while i < data.len() {
        let b = data[i];
        if !in_parens {
            if b == b'(' {
                in_parens = true;
                current.clear();
            } else if data[i..].starts_with(b"ET") || data[i..].starts_with(b"TD") || data[i..].starts_with(b"Td") || data[i..].starts_with(b"T*") {
                if !out.ends_with('\n') && !out.is_empty() {
                    out.push('\n');
                }
            }
        } else if b == b'\\' && i + 1 < data.len() {
            i += 1;
            match data[i] {
                b'n' => current.push(b'\n'),
                b'r' => current.push(b'\r'),
                b't' => current.push(b'\t'),
                other => current.push(other),
            }
        } else if b == b')' {
            in_parens = false;
            if current.len() >= 2 && current[0] == 0xFE && current[1] == 0xFF {
                let u16s: Vec<u16> = current[2..]
                    .chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                out.push_str(&String::from_utf16_lossy(&u16s));
            } else if let Ok(s) = std::str::from_utf8(&current) {
                out.push_str(s);
            } else {
                for &ch in &current {
                    if (0x20..=0x7E).contains(&ch) {
                        out.push(ch as char);
                    }
                }
            }
            out.push(' ');
        } else {
            current.push(b);
        }
        i += 1;
    }
    out
}

fn extract_ole2_text(bytes: &[u8]) -> String {
    let mut out = String::new();
    // 1. Trích chuỗi UTF-16LE (Word .doc / Excel .xls thường lưu Unicode dưới dạng UTF-16LE)
    let mut u16_run = Vec::new();
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        let code = u16::from_le_bytes([bytes[i], bytes[i + 1]]);
        let valid_char = (0x0020..=0x007E).contains(&code)
            || (0x00A0..=0x024F).contains(&code)
            || (0x1E00..=0x1EFF).contains(&code)
            || code == 0x000A
            || code == 0x000D
            || code == 0x0009;
        if valid_char {
            u16_run.push(code);
        } else {
            if u16_run.len() >= 5 {
                let s = String::from_utf16_lossy(&u16_run);
                out.push_str(&s);
                out.push('\n');
            }
            u16_run.clear();
        }
        i += 2;
    }
    if u16_run.len() >= 5 {
        out.push_str(&String::from_utf16_lossy(&u16_run));
        out.push('\n');
    }

    if out.trim().len() < 40 {
        out.push_str(&extract_printable_utf8_runs(bytes));
    }

    clean_extracted_lines(&out)
}

fn extract_printable_utf8_runs(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut run = Vec::new();
    for &b in bytes {
        if (0x20..=0x7E).contains(&b) || b == b'\n' || b == b'\r' || b == b'\t' {
            run.push(b);
        } else {
            if run.len() >= 6 {
                out.push_str(&String::from_utf8_lossy(&run));
                out.push('\n');
            }
            run.clear();
        }
    }
    if run.len() >= 6 {
        out.push_str(&String::from_utf8_lossy(&run));
    }
    out
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn strip_xml_tags(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len() / 2);
    let mut in_tag = false;
    for ch in xml.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn decode_xml_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#160;", " ")
        .replace("&nbsp;", " ")
}

fn clean_extracted_lines(input: &str) -> String {
    let mut lines = Vec::new();
    for line in input.lines() {
        let trimmed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !trimmed.is_empty() {
            lines.push(trimmed);
        }
    }
    lines.join("\n")
}

