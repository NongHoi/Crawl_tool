use crate::config::{infer_ministry, is_official_gov_domain};
use crate::models::{CrawlSource, DiscoveredFile};
use regex::Regex;
use scraper::{Html, Selector};
use std::sync::OnceLock;
use url::Url;

pub struct ParseOutput {
    pub files: Vec<DiscoveredFile>,
    pub subpages: Vec<String>,
    pub secondary_subpages: Vec<String>,
}

const SUPPORTED_EXTS: &[&str] = &["pdf", "docx", "doc", "xlsx", "xls"];

const SUBPAGE_KEYWORDS: &[&str] = &[
    "bieu-mau",
    "mau-don",
    "mau-to-khai",
    "to-khai",
    "thu-tuc",
    "dich-vu-cong",
    "ho-so",
    "giay-to",
    "khai-bao",
    "ke-khai",
    "thue",
    "tai-ve",
    "download",
    "phieu",
    "dang-ky",
    "y-te",
    "benh-vien",
    "giao-duc",
    "hanh-chinh",
];

const REJECT_ALWAYS_KEYWORDS: &[&str] = &[
    "dự thảo",
    "du-thao",
    "du_thao",
    "duthao",
    "góp ý",
    "gop-y",
    "lấy ý kiến",
    "lay-y-kien",
    "tờ trình",
    "to-trinh",
    "nghị định",
    "nghi-dinh",
    "nd-cp",
    "nđ-cp",
    "nghị quyết",
    "nghi-quyet",
    "nq-cp",
    "chỉ thị",
    "chi-thi",
    "ct-ttg",
    "công điện",
    "cong-dien",
    "cd-ttg",
    "thông tư",
    "thong-tu",
    "quyết định",
    "quyet-dinh",
    "công văn",
    "cong-van",
    "thông báo",
    "thong-bao",
    "danh mục",
    "danh-muc",
    "danh sách",
    "danh-sach",
    "báo cáo",
    "bao-cao",
    "bao_cao",
    "baocao",
    "phụ lục",
    "phu-luc",
    "phu_luc",
    "phuluc",
    "hướng dẫn",
    "huong-dan",
    "huong_dan",
    "huongdan",
    "sổ tay",
    "so-tay",
    "cẩm nang",
    "cam-nang",
    "tập huấn",
    "tap-huan",
    "kế hoạch",
    "ke-hoach",
    "chiến lược",
    "chien-luoc",
    "quy hoạch",
    "quy-hoach",
    "thống kê",
    "thong-ke",
    "tổng hợp",
    "tong-hop",
    "kết quả",
    "ket-qua",
    "quy chế",
    "quy-che",
    "điều lệ",
    "dieu-le",
    "quy trình",
    "quy-trinh",
    "luật số",
    "luat-so",
    "bộ luật",
    "bo-luat",
    "niên giám",
    "kỷ yếu",
    "tài liệu hội nghị",
    "thông cáo",
    "thong-cao",
    "bài phát biểu",
    "phat-bieu",
];

const STRONG_FILLABLE_FORM_KEYWORDS: &[&str] = &[
    "tờ khai",
    "to-khai",
    "to_khai",
    "tokhai",
    "mẫu đơn",
    "mau-don",
    "mau_don",
    "maudon",
    "biểu mẫu",
    "bieu-mau",
    "bieu_mau",
    "bieumau",
    "đơn đề nghị",
    "don-de-nghi",
    "đơn xin",
    "don-xin",
    "giấy đề nghị",
    "giay-de-nghi",
    "giấy đăng ký",
    "giay-dang-ky",
    "giấy xác nhận",
    "giay-xac-nhan",
    "giấy ủy quyền",
    "giay-uy-quyen",
    "phiếu đăng ký",
    "phieu-dang-ky",
    "phiếu khai",
    "phieu-khai",
    "phiếu đề nghị",
    "phieu-de-nghi",
    "phiếu yêu cầu",
    "phieu-yeu-cau",
    "phiếu",
    "phieu",
    "bản khai",
    "ban-khai",
    "bản cam kết",
    "ban-cam-ket",
];

const FORM_KEYWORDS: &[&str] = &[
    "mẫu số",
    "mau-so",
    "mau_so",
    "mẫu ",
    "mau-",
    "mau_",
    "mau0",
    "mau1",
    "mau2",
    "mau3",
    "mau4",
    "mau5",
    "bm-",
    "bm_",
    "bm0",
    "bm1",
    "bm2",
    "tk-",
    "tk_",
    "tk0",
    "tk1",
];

const NON_FORM_KEYWORDS: &[&str] = &[
    "nghị định",
    "nghi-dinh",
    "nd-cp",
    "nđ-cp",
    "nghị quyết",
    "nghi-quyet",
    "nq-cp",
    "chỉ thị",
    "chi-thi",
    "ct-ttg",
    "công điện",
    "cong-dien",
    "cd-ttg",
    "thông tư",
    "thong-tu",
    "quyết định",
    "quyet-dinh",
    "công văn",
    "cong-van",
    "thông báo",
    "thong-bao",
    "danh mục",
    "danh-muc",
    "danh sách",
    "danh-sach",
];

fn decree_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(Nghị\s*định|Công\s*văn|Thông\s*tư|Quyết\s*định|Nghị\s*quyết|Chỉ\s*thị|Công\s*điện|Thông\s*báo)\s*(?:số\s*)?([0-9]+(?:/[0-9]{4})?(?:/[A-ZĐa-zđ0-9\-]+)?)",
        )
        .expect("valid decree regex")
    })
}

fn code_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\b([0-9]{1,5}/[0-9]{4}/(?:NĐ-CP|ND-CP|TT-[A-ZĐ]+|QĐ-[A-ZĐ]+|NQ-CP)|[0-9]{1,5}/(?:QĐ|CV|TB|CĐ|TT|NĐ)-[A-ZĐ0-9\-]+)\b")
            .expect("valid code regex")
    })
}

pub fn parse_html_links(html: &str, base_url: &Url, source: &CrawlSource) -> ParseOutput {
    let document = Html::parse_document(html);
    let a_sel = Selector::parse("a[href]").expect("valid selector");

    let mut files = Vec::new();
    let mut subpages = Vec::new();
    let mut secondary_subpages = Vec::new();

    for element in document.select(&a_sel) {
        let Some(href) = element.value().attr("href") else {
            continue;
        };
        let href = href.trim();
        if href.is_empty()
            || href.starts_with('#')
            || href.starts_with("javascript:")
            || href.starts_with("mailto:")
        {
            continue;
        }

        let Ok(resolved) = base_url.join(href) else {
            continue;
        };
        if resolved.scheme() != "https" && resolved.scheme() != "http" {
            continue;
        }

        let Some(host) = resolved.host_str() else {
            continue;
        };
        if !is_official_gov_domain(host) {
            continue;
        }

        let clean_url = resolved.to_string();
        let path_lower = resolved.path().to_ascii_lowercase();

        if let Some(ext) = detect_supported_ext(&path_lower) {
            let anchor_text: String = element
                .text()
                .collect::<Vec<_>>()
                .join(" ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");

            let title_attr = element
                .value()
                .attr("title")
                .unwrap_or("")
                .trim()
                .to_string();

            let raw_title = if anchor_text.chars().count() >= 6
                && !anchor_text.to_ascii_lowercase().contains("tải về")
                && !anchor_text.to_ascii_lowercase().contains("download")
            {
                anchor_text
            } else if !title_attr.is_empty() {
                title_attr
            } else {
                resolved
                    .path_segments()
                    .and_then(|s| s.last())
                    .unwrap_or("Tai_lieu_chinh_phu")
                    .to_string()
            };

            if !is_fillable_form_candidate(&raw_title, &clean_url, ext) {
                continue;
            }

            let combined_context = format!("{} {}", raw_title, clean_url);
            let decree_number = extract_decree_or_doc_number(&combined_context);
            let ministry = infer_ministry(host, &combined_context, &source.default_ministry);
            let category = classify_category(&combined_context, &source.default_category);

            files.push(DiscoveredFile {
                url: clean_url,
                title: raw_title,
                source_domain: host.to_string(),
                ministry,
                category,
                decree_number,
                file_ext: ext.to_string(),
            });
        } else {
            // Theo dõi trang con chính thống .gov.vn: ưu tiên trang biểu mẫu cùng miền,
            // các trang khác (kể cả liên kết sang cổng .gov.vn khác) đưa vào secondary_subpages
            let base_host = base_url.host_str().unwrap_or("");
            let same_site = host == base_host || host.ends_with(&format!(".{base_host}"));
            if same_site && is_relevant_subpage(&clean_url) {
                subpages.push(clean_url);
            } else if is_crawlable_html_subpage(&clean_url) {
                secondary_subpages.push(clean_url);
            }
        }
    }

    ParseOutput {
        files,
        subpages,
        secondary_subpages,
    }
}

pub fn is_fillable_form_candidate(title: &str, url: &str, _ext: &str) -> bool {
    let hay = format!("{} {}", title, url).to_ascii_lowercase();

    // Tuyệt đối loại bỏ báo cáo, phụ lục, hướng dẫn, sổ tay, kế hoạch, thống kê, quy trình...
    if REJECT_ALWAYS_KEYWORDS.iter().any(|kw| hay.contains(kw)) {
        return false;
    }

    let has_strong_form = STRONG_FILLABLE_FORM_KEYWORDS.iter().any(|kw| hay.contains(kw));
    if has_strong_form {
        return true;
    }

    let has_non_form_kw = NON_FORM_KEYWORDS.iter().any(|kw| hay.contains(kw));
    if has_non_form_kw {
        return false;
    }

    FORM_KEYWORDS.iter().any(|kw| hay.contains(kw))
}

/// Kiểm tra tài liệu có khớp điều kiện lọc do người dùng nhập hay không (hỗ trợ nhiều từ khóa phân tách bởi dấu phẩy).
pub fn matches_custom_condition(doc: &DiscoveredFile, condition: &str) -> bool {
    let cond = condition.trim();
    if cond.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {} {}",
        doc.title,
        doc.url,
        doc.category,
        doc.ministry,
        doc.decree_number.as_deref().unwrap_or("")
    )
    .to_ascii_lowercase();

    cond.split([',', ';'])
        .map(|clause| clause.trim().to_ascii_lowercase())
        .filter(|clause| !clause.is_empty())
        .any(|clause| {
            clause
                .split_whitespace()
                .all(|token| hay.contains(token))
        })
}

fn detect_supported_ext(path_lower: &str) -> Option<&'static str> {
    for &ext in SUPPORTED_EXTS {
        if path_lower.ends_with(&format!(".{ext}")) {
            return Some(ext);
        }
    }
    None
}

fn is_crawlable_html_subpage(url_str: &str) -> bool {
    let lower = url_str.to_ascii_lowercase();
    if lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".png")
        || lower.ends_with(".gif")
        || lower.ends_with(".svg")
        || lower.ends_with(".css")
        || lower.ends_with(".js")
        || lower.ends_with(".zip")
        || lower.ends_with(".rar")
        || lower.ends_with(".mp4")
        || lower.ends_with(".mp3")
        || lower.contains("login")
        || lower.contains("dang-nhap")
        || lower.contains("rss")
        || lower.contains("/feed")
        || lower.contains("/tin-tuc")
        || lower.contains("/su-kien")
        || lower.contains("/video")
        || lower.contains("/hinh-anh")
        || lower.contains("/gioi-thieu")
        || lower.contains("/lien-he")
        || lower.contains("/hoi-dap")
        || lower.contains("/so-do-trang")
        || lower.contains("/tag/")
        || lower.contains("/author/")
        || lower.contains("du-thao")
        || lower.contains("gop-y")
        || lower.contains("lay-y-kien")
        || lower.contains("chi-dao-dieu-hanh")
    {
        return false;
    }
    true
}

fn is_relevant_subpage(url_str: &str) -> bool {
    if !is_crawlable_html_subpage(url_str) {
        return false;
    }
    let lower = url_str.to_ascii_lowercase();
    SUBPAGE_KEYWORDS.iter().any(|kw| lower.contains(kw))
}

fn extract_decree_or_doc_number(text: &str) -> Option<String> {
    if let Some(caps) = decree_regex().captures(text) {
        let kind = caps.get(1).map(|m| m.as_str()).unwrap_or("").trim();
        let num = caps.get(2).map(|m| m.as_str()).unwrap_or("").trim();
        if !kind.is_empty() && !num.is_empty() {
            return Some(format!("{} số {}", kind, num));
        }
    }
    if let Some(caps) = code_regex().captures(text) {
        let code = caps.get(1).map(|m| m.as_str()).unwrap_or("").trim();
        if !code.is_empty() {
            let lower = code.to_ascii_uppercase();
            if lower.contains("NĐ-CP") || lower.contains("ND-CP") {
                return Some(format!("Nghị định số {}", code));
            }
            if lower.contains("TT-") {
                return Some(format!("Thông tư số {}", code));
            }
            if lower.contains("QĐ-") || lower.contains("QD-") {
                return Some(format!("Quyết định số {}", code));
            }
            if lower.contains("CĐ-") || lower.contains("CD-") {
                return Some(format!("Công điện số {}", code));
            }
            return Some(format!("Văn bản số {}", code));
        }
    }
    None
}

fn classify_category(context: &str, fallback: &str) -> String {
    let lower = context.to_ascii_lowercase();
    if lower.contains("nghị định") || lower.contains("nghi-dinh") || lower.contains("nd-cp") || lower.contains("nđ-cp") {
        return "Nghị định".to_string();
    }
    if lower.contains("công văn") || lower.contains("cong-van") || lower.contains("cv-") {
        return "Công văn".to_string();
    }
    if lower.contains("thông tư") || lower.contains("thong-tu") || lower.contains("tt-") {
        return "Thông tư".to_string();
    }
    if lower.contains("thuế") || lower.contains("thue") || lower.contains("tờ khai") || lower.contains("to-khai") {
        return "Thuế & Tờ khai".to_string();
    }
    if lower.contains("bệnh viện") || lower.contains("y tế") || lower.contains("khám chữa bệnh") {
        return "Bệnh viện & Y tế".to_string();
    }
    if lower.contains("giáo dục") || lower.contains("đào tạo") || lower.contains("tuyển sinh") {
        return "Giáo dục & Đào tạo".to_string();
    }
    if lower.contains("hành chính") || lower.contains("biểu mẫu") || lower.contains("mẫu đơn") {
        return "Hành chính & Biểu mẫu".to_string();
    }
    if lower.contains("quyết định") || lower.contains("qdttg") || lower.contains("qđ-") {
        return "Quyết định".to_string();
    }
    fallback.to_string()
}

