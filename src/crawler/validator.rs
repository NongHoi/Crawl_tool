use crate::config::{is_official_gov_domain, MAX_FORM_FILE_BYTES, MAX_FORM_PDF_PAGES};
use crate::models::{DiscoveredFile, InspectionReport, InspectionStepResult};
use regex::Regex;
use std::io::{Cursor, Read};
use std::sync::OnceLock;
use zip::ZipArchive;

fn personal_email_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)[a-z0-9._%+\-]+@(?:gmail\.com|yahoo\.com|hotmail\.com|outlook\.com)")
            .expect("valid email regex")
    })
}

fn cccd_filled_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:CCCD|CMND|Căn cước công dân)\s*[:：]\s*[0-9]{9,12}")
            .expect("valid cccd regex")
    })
}

fn personal_phone_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:Di động|SĐT cá nhân|Số điện thoại cá nhân)\s*[:：]\s*(?:\+84|0)[35789][0-9]{8}")
            .expect("valid phone regex")
    })
}

/// Quy trình kiểm định 5 bước bắt buộc trước khi lưu bất kỳ tệp nào xuống máy.
pub fn run_pre_save_inspection(
    doc: &DiscoveredFile,
    bytes: &[u8],
    sha256: &str,
    is_duplicate_hash: bool,
) -> InspectionReport {
    let mut steps = Vec::with_capacity(5);
    let mut extracted_text = String::new();

    // BƯỚC 1: Kiểm định nguồn gốc hợp pháp & loại trừ trang HTML lỗi
    let step1 = inspect_origin_and_payload(&doc.source_domain, bytes);
    let s1_ok = step1.passed;
    steps.push(step1);

    // BƯỚC 2: Kiểm định định dạng chuẩn, font chữ & cấu trúc form điền
    let step2 = if s1_ok {
        inspect_format_and_layout(&doc.file_ext, &doc.title, bytes, &mut extracted_text)
    } else {
        InspectionStepResult {
            step_name: "2. Định dạng & bố cục",
            passed: false,
            detail: "Bỏ qua do không đạt Bước 1".to_string(),
        }
    };
    let s2_ok = step2.passed;
    steps.push(step2);

    // BƯỚC 3: Kiểm định văn bản hiện hành (loại bỏ bản nháp / hết hiệu lực)
    let step3 = if s2_ok {
        inspect_legal_validity(&doc.title, &extracted_text)
    } else {
        InspectionStepResult {
            step_name: "3. Văn bản hiện hành",
            passed: false,
            detail: "Bỏ qua do không đạt Bước 2".to_string(),
        }
    };
    let s3_ok = step3.passed;
    steps.push(step3);

    // BƯỚC 4: Kiểm định bảo mật (không chứa thông tin cá nhân / tổ chức tư nhân)
    let step4 = if s3_ok {
        inspect_privacy_and_pii(&doc.title, &extracted_text)
    } else {
        InspectionStepResult {
            step_name: "4. Bảo mật & PII",
            passed: false,
            detail: "Bỏ qua do không đạt Bước 3".to_string(),
        }
    };
    let s4_ok = step4.passed;
    steps.push(step4);

    // BƯỚC 5: Kiểm định toàn vẹn SHA-256 & chống trùng lặp
    let step5 = if s4_ok {
        inspect_integrity_and_dedup(sha256, is_duplicate_hash)
    } else {
        InspectionStepResult {
            step_name: "5. Toàn vẹn SHA-256",
            passed: false,
            detail: "Bỏ qua do không đạt Bước 4".to_string(),
        }
    };
    steps.push(step5);

    let passed_count = steps.iter().filter(|s| s.passed).count();
    let total_count = steps.len();
    let all_passed = passed_count == total_count;

    let failure_reason = steps
        .iter()
        .find(|s| !s.passed)
        .map(|s| format!("[{}] {}", s.step_name, s.detail));

    let summary = if all_passed {
        format!("Đạt kiểm định ({}/{})", passed_count, total_count)
    } else {
        format!("Không đạt ({}/{})", passed_count, total_count)
    };

    InspectionReport {
        passed: all_passed,
        steps,
        failure_reason,
        summary,
    }
}

fn inspect_origin_and_payload(domain: &str, bytes: &[u8]) -> InspectionStepResult {
    if !is_official_gov_domain(domain) {
        return InspectionStepResult {
            step_name: "1. Nguồn chính thống",
            passed: false,
            detail: format!("Tên miền {domain} không thuộc danh sách .gov.vn chính thống"),
        };
    }
    if bytes.len() < 1024 {
        return InspectionStepResult {
            step_name: "1. Nguồn chính thống",
            passed: false,
            detail: format!("Dung lượng tệp quá nhỏ ({} bytes)", bytes.len()),
        };
    }
    if bytes.len() > MAX_FORM_FILE_BYTES {
        return InspectionStepResult {
            step_name: "1. Nguồn chính thống",
            passed: false,
            detail: format!(
                "Dung lượng tệp quá lớn ({:.1} MB > {:.1} MB), có dấu hiệu là văn bản dài chứ không phải form điền",
                bytes.len() as f64 / (1024.0 * 1024.0),
                MAX_FORM_FILE_BYTES as f64 / (1024.0 * 1024.0)
            ),
        };
    }
    let head_prefix =
        String::from_utf8_lossy(&bytes[..bytes.len().min(300)]).to_ascii_lowercase();
    if head_prefix.contains("<!doctype html") || head_prefix.contains("<html") {
        return InspectionStepResult {
            step_name: "1. Nguồn chính thống",
            passed: false,
            detail: "Máy chủ trả về trang HTML lỗi thay vì tệp văn bản".to_string(),
        };
    }
    InspectionStepResult {
        step_name: "1. Nguồn chính thống",
        passed: true,
        detail: format!("Hợp lệ từ {domain} ({} bytes)", bytes.len()),
    }
}

fn inspect_format_and_layout(
    ext: &str,
    title: &str,
    bytes: &[u8],
    extracted_text: &mut String,
) -> InspectionStepResult {
    let title_lower = title.to_ascii_lowercase();
    for forbidden in [
        "dự thảo",
        "nghị định",
        "nghị quyết",
        "thông tư",
        "quyết định",
        "công văn",
        "chỉ thị",
        "công điện",
        "tờ trình",
        "góp ý",
        "lấy ý kiến",
        "báo cáo",
        "phụ lục",
        "hướng dẫn",
        "sổ tay",
        "cẩm nang",
        "kế hoạch",
        "thống kê",
        "tổng hợp",
        "thông báo",
        "quy chế",
        "điều lệ",
    ] {
        if title_lower.contains(forbidden) {
            return InspectionStepResult {
                step_name: "2. Định dạng & bố cục",
                passed: false,
                detail: format!(
                    "Từ chối dạng '{forbidden}' — chỉ nhận tài liệu form điền"
                ),
            };
        }
    }

    match ext.to_ascii_lowercase().as_str() {
        "pdf" => {
            let search_window = &bytes[..bytes.len().min(1024)];
            if !search_window.windows(5).any(|w| w == b"%PDF-") {
                return InspectionStepResult {
                    step_name: "2. Định dạng & bố cục",
                    passed: false,
                    detail: "Tệp PDF thiếu header chuẩn %PDF-".to_string(),
                };
            }
            let tail_start = bytes.len().saturating_sub(2048);
            if !bytes[tail_start..].windows(5).any(|w| w == b"%%EOF") {
                return InspectionStepResult {
                    step_name: "2. Định dạng & bố cục",
                    passed: false,
                    detail: "Tệp PDF bị cắt cụt (thiếu %%EOF), có nguy cơ lỗi bố cục".to_string(),
                };
            }
            let page_count = count_pdf_pages(bytes);
            if page_count > MAX_FORM_PDF_PAGES {
                return InspectionStepResult {
                    step_name: "2. Định dạng & bố cục",
                    passed: false,
                    detail: format!(
                        "Tài liệu PDF dài ({} trang > {} trang), là văn bản dài chứ không phải form điền",
                        page_count, MAX_FORM_PDF_PAGES
                    ),
                };
            }
            let sample = String::from_utf8_lossy(&bytes[..bytes.len().min(65536)]);
            *extracted_text = sample.into_owned();
            InspectionStepResult {
                step_name: "2. Định dạng & bố cục",
                passed: true,
                detail: format!("PDF biểu mẫu đạt chuẩn (%PDF- / %%EOF, ~{} trang)", page_count.max(1)),
            }
        }
        "docx" | "xlsx" => {
            if !bytes.starts_with(b"PK\x03\x04") {
                return InspectionStepResult {
                    step_name: "2. Định dạng & bố cục",
                    passed: false,
                    detail: format!("Tệp .{ext} không đúng chữ ký ZIP/OOXML"),
                };
            }
            let mut archive = match ZipArchive::new(Cursor::new(bytes)) {
                Ok(a) => a,
                Err(e) => {
                    return InspectionStepResult {
                        step_name: "2. Định dạng & bố cục",
                        passed: false,
                        detail: format!("Tệp .{ext} bị hỏng cấu trúc ZIP: {e}"),
                    };
                }
            };
            if archive.by_name("[Content_Types].xml").is_err() {
                return InspectionStepResult {
                    step_name: "2. Định dạng & bố cục",
                    passed: false,
                    detail: format!("Tệp .{ext} thiếu [Content_Types].xml"),
                };
            }

            let xml_target = if ext.eq_ignore_ascii_case("docx") {
                "word/document.xml"
            } else {
                "xl/sharedStrings.xml"
            };

            if let Ok(mut f) = archive.by_name(xml_target) {
                let mut xml = String::new();
                if f.read_to_string(&mut xml).is_err() {
                    return InspectionStepResult {
                        step_name: "2. Định dạng & bố cục",
                        passed: false,
                        detail: format!("Lỗi giải mã UTF-8 trong {xml_target} (nguy cơ lỗi chữ)"),
                    };
                }
                if xml.contains('\u{FFFD}') {
                    return InspectionStepResult {
                        step_name: "2. Định dạng & bố cục",
                        passed: false,
                        detail: "Phát hiện ký tự lỗi font/mã hóa (U+FFFD) trong văn bản".to_string(),
                    };
                }
                if ext.eq_ignore_ascii_case("docx") {
                    let tbl_open = xml.matches("<w:tbl>").count() + xml.matches("<w:tbl ").count();
                    let tbl_close = xml.matches("</w:tbl>").count();
                    if tbl_open != tbl_close {
                        return InspectionStepResult {
                            step_name: "2. Định dạng & bố cục",
                            passed: false,
                            detail: "Cấu trúc bảng XML (<w:tbl>) trong DOCX không cân xứng".to_string(),
                        };
                    }
                    let plain_len = estimate_xml_plain_text_len(&xml);
                    let xml_lower = xml.to_ascii_lowercase();
                    let has_fill_blanks = xml.contains("...")
                        || xml.contains('\u{2026}')
                        || xml.contains("___")
                        || xml.contains('☐')
                        || xml.contains('□')
                        || xml.contains("[ ]")
                        || xml.contains("<w:ffData")
                        || xml.contains("<w:checkBox")
                        || xml.contains("<w:sdt");
                    let has_form_prompts = xml_lower.contains("kính gửi")
                        || xml_lower.contains("họ và tên")
                        || xml_lower.contains("ngày sinh")
                        || xml_lower.contains("địa chỉ")
                        || xml_lower.contains("số điện thoại")
                        || xml_lower.contains("cccd")
                        || xml_lower.contains("cmnd")
                        || xml_lower.contains("mã số thuế")
                        || xml_lower.contains("người khai")
                        || xml_lower.contains("người làm đơn")
                        || xml_lower.contains("chữ ký")
                        || xml_lower.contains("mẫu đơn")
                        || xml_lower.contains("tờ khai")
                        || xml_lower.contains("đơn đề nghị")
                        || xml_lower.contains("phiếu");
                    let has_non_form_heading = xml_lower.contains("dự thảo")
                        || xml_lower.contains("căn cứ luật")
                        || xml_lower.contains("căn cứ nghị định")
                        || xml_lower.contains("nơi nhận:")
                        || xml_lower.contains("kt. bộ trưởng")
                        || xml_lower.contains("tm. chính phủ")
                        || (xml_lower.contains("điều 1.")
                            && xml_lower.contains("điều 2.")
                            && xml_lower.contains("điều 3."))
                        || ((xml_lower.contains("báo cáo")
                            || xml_lower.contains("hướng dẫn sử dụng")
                            || xml_lower.contains("tài liệu hướng dẫn")
                            || xml_lower.contains("kế hoạch thực hiện"))
                            && !has_form_prompts);

                    if has_non_form_heading {
                        return InspectionStepResult {
                            step_name: "2. Định dạng & bố cục",
                            passed: false,
                            detail: "Nội dung là dự thảo/nghị định/văn bản dài, không phải form điền"
                                .to_string(),
                        };
                    }

                    let is_fillable = has_fill_blanks || (tbl_open > 0 && has_form_prompts);
                    if !is_fillable {
                        return InspectionStepResult {
                            step_name: "2. Định dạng & bố cục",
                            passed: false,
                            detail: "Tệp Word không có ô điền (..., ___, ☐) hoặc trường khai báo"
                                .to_string(),
                        };
                    }
                    if plain_len > 15_000 {
                        return InspectionStepResult {
                            step_name: "2. Định dạng & bố cục",
                            passed: false,
                            detail: format!(
                                "Tài liệu Word quá dài (~{} ký tự > 15,000), là văn bản dài",
                                plain_len
                            ),
                        };
                    }
                } else {
                    let xml_lower = xml.to_ascii_lowercase();
                    let is_report_sheet = (xml_lower.contains("báo cáo")
                        || xml_lower.contains("hướng dẫn")
                        || xml_lower.contains("tổng hợp"))
                        && !(xml_lower.contains("tờ khai")
                            || xml_lower.contains("mẫu")
                            || xml_lower.contains("phiếu")
                            || xml_lower.contains("đăng ký"));
                    if is_report_sheet {
                        return InspectionStepResult {
                            step_name: "2. Định dạng & bố cục",
                            passed: false,
                            detail: "Bảng tính Excel là báo cáo/tổng hợp, không phải biểu mẫu điền"
                                .to_string(),
                        };
                    }
                }
                *extracted_text = xml;
            }

            InspectionStepResult {
                step_name: "2. Định dạng & bố cục",
                passed: true,
                detail: format!("OOXML .{ext} toàn vẹn, không lỗi chữ/bảng"),
            }
        }
        "doc" | "xls" => {
            const OLE2_MAGIC: &[u8] = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1";
            if bytes.len() < 2048 || !bytes.starts_with(OLE2_MAGIC) {
                return InspectionStepResult {
                    step_name: "2. Định dạng & bố cục",
                    passed: false,
                    detail: "Tệp .doc/.xls không đúng chữ ký nhị phân OLE2 chuẩn".to_string(),
                };
            }
            InspectionStepResult {
                step_name: "2. Định dạng & bố cục",
                passed: true,
                detail: format!("OLE2 .{ext} đạt chuẩn nhị phân"),
            }
        }
        _ => InspectionStepResult {
            step_name: "2. Định dạng & bố cục",
            passed: false,
            detail: format!("Định dạng không được hỗ trợ: {ext}"),
        },
    }
}

fn inspect_legal_validity(title: &str, extracted_text: &str) -> InspectionStepResult {
    let lower_title = title.to_ascii_lowercase();
    let head_text = extracted_text
        .chars()
        .take(4000)
        .collect::<String>()
        .to_ascii_lowercase();

    if lower_title.contains("hết hiệu lực toàn bộ")
        || lower_title.contains("đã bị bãi bỏ")
        || lower_title.contains("bản nháp")
        || lower_title.contains("dự thảo")
        || head_text.contains("bản nháp chưa ban hành")
        || head_text.contains("dự thảo")
    {
        return InspectionStepResult {
            step_name: "3. Văn bản hiện hành",
            passed: false,
            detail: "Tài liệu có dấu hiệu hết hiệu lực hoặc là bản nháp chưa ban hành".to_string(),
        };
    }

    InspectionStepResult {
        step_name: "3. Văn bản hiện hành",
        passed: true,
        detail: "Phù hợp quy định văn bản hiện hành".to_string(),
    }
}

fn inspect_privacy_and_pii(title: &str, extracted_text: &str) -> InspectionStepResult {
    for source in [title, extracted_text] {
        if personal_email_regex().is_match(source) {
            return InspectionStepResult {
                step_name: "4. Bảo mật & PII",
                passed: false,
                detail: "Phát hiện email cá nhân (gmail/yahoo/...) trong nội dung".to_string(),
            };
        }
        if cccd_filled_regex().is_match(source) {
            return InspectionStepResult {
                step_name: "4. Bảo mật & PII",
                passed: false,
                detail: "Phát hiện số CCCD/CMND cá nhân đã điền sẵn".to_string(),
            };
        }
        if personal_phone_regex().is_match(source) {
            return InspectionStepResult {
                step_name: "4. Bảo mật & PII",
                passed: false,
                detail: "Phát hiện số điện thoại cá nhân đã điền sẵn".to_string(),
            };
        }
    }

    InspectionStepResult {
        step_name: "4. Bảo mật & PII",
        passed: true,
        detail: "Không chứa thông tin cá nhân / tổ chức tư nhân".to_string(),
    }
}

fn inspect_integrity_and_dedup(sha256: &str, is_duplicate_hash: bool) -> InspectionStepResult {
    if sha256.len() != 64 {
        return InspectionStepResult {
            step_name: "5. Toàn vẹn SHA-256",
            passed: false,
            detail: "Mã băm SHA-256 không hợp lệ".to_string(),
        };
    }
    if is_duplicate_hash {
        return InspectionStepResult {
            step_name: "5. Toàn vẹn SHA-256",
            passed: false,
            detail: "Nội dung tệp đã tồn tại trong CSDL (trùng SHA-256)".to_string(),
        };
    }
    InspectionStepResult {
        step_name: "5. Toàn vẹn SHA-256",
        passed: true,
        detail: format!("SHA-256 duy nhất ({}..)", &sha256[..12]),
    }
}

fn count_pdf_pages(bytes: &[u8]) -> usize {
    let needle = b"/Type";
    let mut count = 0usize;
    let mut i = 0usize;
    while i + needle.len() < bytes.len() {
        if &bytes[i..i + needle.len()] == needle {
            let mut j = i + needle.len();
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if bytes[j..].starts_with(b"/Page") {
                let after = j + 5;
                if after >= bytes.len() || bytes[after] != b's' {
                    count += 1;
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    count
}

fn estimate_xml_plain_text_len(xml: &str) -> usize {
    let mut in_tag = false;
    let mut count = 0usize;
    for ch in xml.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag && !ch.is_whitespace() => count += 1,
            _ => {}
        }
    }
    count
}
