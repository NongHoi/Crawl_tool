use crate::models::DiscoveredFile;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

/// Làm sạch tên thư mục hoặc tên tệp để hợp lệ trên hệ thống tệp Windows.
pub fn sanitize_windows_name(input: &str, max_chars: usize) -> String {
    let invalid = ['\\', '/', ':', '*', '?', '"', '<', '>', '|', '\r', '\n', '\t'];
    let mut cleaned: String = input
        .chars()
        .map(|c| if invalid.contains(&c) || c.is_control() { '-' } else { c })
        .collect();

    // Gom nhiều dấu '-' hoặc khoảng trắng liên tiếp
    while cleaned.contains("  ") {
        cleaned = cleaned.replace("  ", " ");
    }
    while cleaned.contains("--") {
        cleaned = cleaned.replace("--", "-");
    }

    let trimmed = cleaned.trim().trim_matches(|c| c == '.' || c == ' ' || c == '-');
    let result: String = trimmed.chars().take(max_chars).collect();
    let final_str = result.trim().trim_matches(|c| c == '.' || c == ' ');
    if final_str.is_empty() {
        "Tai_lieu_chinh_phu".to_string()
    } else {
        final_str.to_string()
    }
}

/// Tính mã băm SHA-256 của dữ liệu tệp tải về.
pub fn compute_sha256(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{:02x}", b)).collect()
}

/// Trích xuất tên tệp gốc từ URL, giữ nguyên phần mở rộng chuẩn.
pub fn extract_filename_from_url(url_str: &str, ext: &str) -> String {
    if let Ok(parsed) = url::Url::parse(url_str) {
        if let Some(segments) = parsed.path_segments() {
            if let Some(last) = segments.last() {
                let decoded = percent_decode_utf8(last);
                let safe = sanitize_windows_name(&decoded, 90);
                if !safe.is_empty() {
                    if safe.to_ascii_lowercase().ends_with(&format!(".{}", ext.to_ascii_lowercase())) {
                        return safe;
                    }
                    return format!("{}.{}", safe, ext);
                }
            }
        }
    }
    format!("van_ban.{}", ext)
}

fn percent_decode_utf8(input: &str) -> String {
    let mut bytes = Vec::with_capacity(input.len());
    let raw = input.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' && i + 2 < raw.len() {
            if let (Some(h), Some(l)) = (hex_val(raw[i + 1]), hex_val(raw[i + 2])) {
                bytes.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        bytes.push(raw[i]);
        i += 1;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Tạo đường dẫn thư mục phân cấp rõ ràng theo Bộ/Ban/Ngành -> Phân loại -> Nghị định/Số hiệu.
pub fn build_target_directory(base_dir: &Path, doc: &DiscoveredFile) -> PathBuf {
    let ministry_part = sanitize_windows_name(&doc.ministry, 60);
    let category_part = sanitize_windows_name(&doc.category, 50);

    // Thư mục cấp 1 ghi rõ Bộ ban ngành và lĩnh vực
    let top_folder = if ministry_part.eq_ignore_ascii_case(&category_part) {
        ministry_part
    } else {
        format!("{} - {}", ministry_part, category_part)
    };

    let mut target = base_dir.join(sanitize_windows_name(&top_folder, 100));

    // Thư mục cấp 2 ghi rõ Nghị định số / Công văn số / Thông tư số nếu có
    if let Some(ref decree) = doc.decree_number {
        let sub = sanitize_windows_name(decree, 70);
        if !sub.is_empty() {
            target = target.join(sub);
        }
    }

    target
}

/// Lưu tệp xuống ổ đĩa với tên không trùng lặp, tạo thư mục tự động.
pub fn save_document_file(
    base_dir: &Path,
    doc: &DiscoveredFile,
    bytes: &[u8],
) -> std::io::Result<(String, PathBuf)> {
    let target_dir = build_target_directory(base_dir, doc);
    fs::create_dir_all(&target_dir)?;

    let raw_name = extract_filename_from_url(&doc.url, &doc.file_ext);
    let mut final_path = target_dir.join(&raw_name);
    let mut final_name = raw_name.clone();

    // Tránh ghi đè nếu đã có tệp cùng tên nhưng nội dung khác
    if final_path.exists() {
        let stem = Path::new(&raw_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("van_ban");
        let ext = Path::new(&raw_name)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or(&doc.file_ext);

        for idx in 1..=999 {
            let candidate = format!("{}_{}.{}", stem, idx, ext);
            let candidate_path = target_dir.join(&candidate);
            if !candidate_path.exists() {
                final_name = candidate;
                final_path = candidate_path;
                break;
            }
        }
    }

    fs::write(&final_path, bytes)?;
    Ok((final_name, final_path))
}

