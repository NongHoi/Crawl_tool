mod config;
mod converter;
mod crawler;
mod db;
mod models;
mod storage;
mod web_server;

use crate::config::{APP_NAME, DB_FILENAME};
use crate::web_server::{run_server, SharedAppState};
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

fn resolve_db_path() -> PathBuf {
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(dir) = exe_path.parent() {
            return dir.join(DB_FILENAME);
        }
    }
    PathBuf::from(DB_FILENAME)
}

fn launch_ui_window(url: &str) {
    let edge_candidates = [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ];
    for edge in edge_candidates {
        if std::path::Path::new(edge).exists()
            && Command::new(edge)
                .args([
                    &format!("--app={url}"),
                    "--window-size=1260,820",
                ])
                .spawn()
                .is_ok()
        {
            return;
        }
    }

    let chrome_candidates = [
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
    ];
    for chrome in chrome_candidates {
        if std::path::Path::new(chrome).exists()
            && Command::new(chrome)
                .args([
                    &format!("--app={url}"),
                    "--window-size=1260,820",
                ])
                .spawn()
                .is_ok()
        {
            return;
        }
    }

    let _ = Command::new("cmd").args(["/C", "start", "", url]).spawn();
}

fn main() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Không khởi tạo được Tokio runtime");

    let db_path = resolve_db_path();
    let state = Arc::new(Mutex::new(SharedAppState::new(db_path)));

    rt.block_on(async move {
        let listener = match TcpListener::bind("127.0.0.1:38421").await {
            Ok(l) => l,
            Err(_) => TcpListener::bind("127.0.0.1:0")
                .await
                .expect("Không mở được cổng HTTP nội bộ"),
        };

        let port = listener
            .local_addr()
            .expect("Không đọc được địa chỉ cổng")
            .port();
        let url = format!("http://127.0.0.1:{port}");

        println!("{APP_NAME}");
        println!("Giao diện React đang chạy tại: {url}");
        println!("Giữ cửa sổ này mở khi đang sử dụng tool (nhấn Ctrl+C hoặc đóng để thoát).");

        tokio::spawn(run_server(listener, state));
        launch_ui_window(&url);

        let _ = tokio::signal::ctrl_c().await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{infer_ministry, is_official_gov_domain};
    use crate::crawler::parser::{
        is_fillable_form_candidate, matches_custom_condition, parse_html_links,
    };
    use crate::crawler::validator::run_pre_save_inspection;
    use crate::db::Database;
    use crate::models::{
        AllowedFileTypes, CrawlSource, DiscoveredFile, DocumentRecord, SourceCategoryFilter,
    };
    use crate::storage::{build_target_directory, sanitize_windows_name};
    use std::io::Write;
    use url::Url;

    #[test]
    fn test_official_domain_whitelist() {
        assert!(is_official_gov_domain("vanban.chinhphu.vn"));
        assert!(is_official_gov_domain("datafiles.chinhphu.vn"));
        assert!(is_official_gov_domain("www.gdt.gov.vn"));
        assert!(is_official_gov_domain("moh.gov.vn"));
        assert!(is_official_gov_domain("vbpl.vn"));
        assert!(!is_official_gov_domain("example.com"));
        assert!(!is_official_gov_domain("fake-chinhphu.com"));
    }

    #[test]
    fn test_ministry_inference_and_folder_structure() {
        let ministry = infer_ministry(
            "datafiles.chinhphu.vn",
            "Nghị định số 123/2020/NĐ-CP quy định về hóa đơn",
            "Chính phủ",
        );
        assert_eq!(ministry, "Chính phủ");

        let doc = DiscoveredFile {
            url: "https://datafiles.chinhphu.vn/cpp/files/123-nd-cp.pdf".to_string(),
            title: "Nghị định số 123/2020/NĐ-CP".to_string(),
            source_domain: "datafiles.chinhphu.vn".to_string(),
            ministry: "Chính phủ".to_string(),
            category: "Nghị định".to_string(),
            decree_number: Some("Nghị định số 123/2020/NĐ-CP".to_string()),
            file_ext: "pdf".to_string(),
        };
        let dir = build_target_directory(PathBuf::from(r"C:\GovDocs").as_path(), &doc);
        let dir_str = dir.to_string_lossy();
        assert!(dir_str.contains("Chính phủ - Nghị định"));
        assert!(dir_str.contains("Nghị định số 123-2020-NĐ-CP"));
        assert!(!sanitize_windows_name("a/b:c*d?", 50).contains('/'));
    }

    #[test]
    fn test_html_parser_extracts_official_links_only() {
        let html = r#"
            <html><body>
                <a href="https://datafiles.chinhphu.vn/cpp/files/bieu-mau/mau-don-01.docx">Mẫu đơn đề nghị cấp giấy phép</a>
                <a href="https://datafiles.chinhphu.vn/cpp/files/vbpq/2026/12/du-thao-nd.pdf">Dự thảo Nghị định số 123/2020/NĐ-CP</a>
                <a href="https://unofficial-site.com/mau-don.pdf">Fake Form</a>
                <a href="/he-thong-van-ban?page=2">Trang 2</a>
            </body></html>
        "#;
        let base = Url::parse("https://vanban.chinhphu.vn/he-thong-van-ban").unwrap();
        let src = CrawlSource {
            name: "Chính phủ".to_string(),
            url: base.to_string(),
            default_ministry: "Chính phủ".to_string(),
            default_category: "Biểu mẫu".to_string(),
            filter_group: SourceCategoryFilter::GovernmentDecrees,
        };
        let out = parse_html_links(html, &base, &src);
        assert_eq!(out.files.len(), 1);
        assert_eq!(out.files[0].file_ext, "docx");
        assert_eq!(out.files[0].ministry, "Chính phủ");
        assert_eq!(out.subpages.len() + out.secondary_subpages.len(), 1);
    }

    #[test]
    fn test_pre_save_inspection_pipeline() {
        let dummy_sha = "a".repeat(64);
        let doc_pdf = DiscoveredFile {
            url: "https://datafiles.chinhphu.vn/mau-don-01.pdf".to_string(),
            title: "Mẫu đơn đề nghị cấp phép".to_string(),
            source_domain: "datafiles.chinhphu.vn".to_string(),
            ministry: "Chính phủ".to_string(),
            category: "Biểu mẫu".to_string(),
            decree_number: None,
            file_ext: "pdf".to_string(),
        };

        // 1. Reject HTML disguised as PDF
        let fake_pdf = b"<!DOCTYPE html><html><body>404 Not Found</body></html>".repeat(30);
        let r1 = run_pre_save_inspection(&doc_pdf, &fake_pdf, &dummy_sha, false);
        assert!(!r1.passed);

        // 2. Accept valid minimal PDF
        let mut valid_pdf = b"%PDF-1.7\n".to_vec();
        valid_pdf.extend_from_slice(&vec![b' '; 1200]);
        valid_pdf.extend_from_slice(b"\n%%EOF\n");
        let r2 = run_pre_save_inspection(&doc_pdf, &valid_pdf, &dummy_sha, false);
        assert!(r2.passed);
        assert_eq!(r2.summary, "Đạt kiểm định (5/5)");

        // 3. Reject PDF containing personal gmail
        let mut pii_pdf = b"%PDF-1.7\nContact: nguyenvana@gmail.com\n".to_vec();
        pii_pdf.extend_from_slice(&vec![b' '; 1200]);
        pii_pdf.extend_from_slice(b"\n%%EOF\n");
        let r3 = run_pre_save_inspection(&doc_pdf, &pii_pdf, &dummy_sha, false);
        assert!(!r3.passed);

        // 4. Reject expired/draft document
        let mut draft_doc = doc_pdf.clone();
        draft_doc.title = "Nghị định (Hết hiệu lực toàn bộ)".to_string();
        let r4 = run_pre_save_inspection(&draft_doc, &valid_pdf, &dummy_sha, false);
        assert!(!r4.passed);

        // 5. Reject duplicate SHA-256
        let r5 = run_pre_save_inspection(&doc_pdf, &valid_pdf, &dummy_sha, true);
        assert!(!r5.passed);

        // 6. Accept valid fillable DOCX with balanced <w:tbl> and fill-in prompts
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("[Content_Types].xml", opts).unwrap();
            zip.write_all(&vec![b' '; 1200]).unwrap();
            zip.start_file("word/document.xml", opts).unwrap();
            zip.write_all(
                "<w:document><w:body><w:tbl><w:t>Họ và tên: ...............</w:t></w:tbl></w:body></w:document>".as_bytes(),
            )
            .unwrap();
            zip.finish().unwrap();
        }
        let docx_bytes = buf.into_inner();
        let mut doc_docx = doc_pdf.clone();
        doc_docx.title = "Mẫu đơn đề nghị cấp giấy phép".to_string();
        doc_docx.file_ext = "docx".to_string();
        let r6 = run_pre_save_inspection(&doc_docx, &docx_bytes, &dummy_sha, false);
        assert!(r6.passed);

        // 7. Reject long PDF (> 10 pages)
        let mut long_pdf = b"%PDF-1.7\n".to_vec();
        for _ in 0..15 {
            long_pdf.extend_from_slice(b"/Type /Page\n");
        }
        long_pdf.extend_from_slice(&vec![b' '; 1200]);
        long_pdf.extend_from_slice(b"\n%%EOF\n");
        let r7 = run_pre_save_inspection(&doc_pdf, &long_pdf, &dummy_sha, false);
        assert!(!r7.passed);

        // 8. Reject reports, guides, and appendices even if valid PDF
        let mut report_doc = doc_pdf.clone();
        report_doc.title = "Báo cáo tổng hợp năm 2026".to_string();
        assert!(!run_pre_save_inspection(&report_doc, &valid_pdf, &dummy_sha, false).passed);
    }

    #[test]
    fn test_sqlite_persistence_and_dedup() {
        let temp_db = std::env::temp_dir().join("test_gov_crawler_vn.db");
        let _ = std::fs::remove_file(&temp_db);

        let db = Database::open(&temp_db).unwrap();
        db.set_setting("output_dir", r"D:\TaiLieuChinhPhu").unwrap();
        assert_eq!(
            db.get_setting("output_dir").unwrap().as_deref(),
            Some(r"D:\TaiLieuChinhPhu")
        );

        let rec = DocumentRecord {
            id: 0,
            title: "Nghị định 123".to_string(),
            url: "https://datafiles.chinhphu.vn/123.pdf".to_string(),
            source_domain: "datafiles.chinhphu.vn".to_string(),
            ministry: "Chính phủ".to_string(),
            category: "Nghị định".to_string(),
            decree_number: "Nghị định số 123/2020/NĐ-CP".to_string(),
            file_name: "123.pdf".to_string(),
            file_ext: "pdf".to_string(),
            file_path: r"D:\TaiLieuChinhPhu\Chính phủ - Nghị định\123.pdf".to_string(),
            sha256: "abc123def456".to_string(),
            file_size: 2048,
            inspection_status: "Đạt kiểm định (5/5)".to_string(),
            crawled_at: "2026-12-09 14:30:00".to_string(),
        };
        db.insert_document(&rec).unwrap();
        assert!(db.url_exists(&rec.url).unwrap());
        assert!(db.sha256_exists(&rec.sha256).unwrap());
        assert_eq!(db.count_documents().unwrap(), 1);

        let _ = std::fs::remove_file(&temp_db);
    }

    #[test]
    fn test_allowed_file_types_selection() {
        let custom = AllowedFileTypes {
            pdf: true,
            docx: true,
            doc: false,
            xlsx: false,
            xls: false,
        };
        assert!(custom.allows("pdf"));
        assert!(custom.allows("DOCX"));
        assert!(!custom.allows("doc"));
        assert!(!custom.allows("xlsx"));
        assert!(custom.any_selected());

        let saved = custom.to_setting_string();
        let restored = AllowedFileTypes::from_setting_string(&saved);
        assert_eq!(restored, custom);
    }

    #[test]
    fn test_appendix_excluded_and_custom_condition() {
        assert!(!is_fillable_form_candidate(
            "Phụ lục I Danh mục thủ tục hành chính",
            "https://moj.gov.vn/phu-luc-1.pdf",
            "pdf"
        ));
        assert!(!is_fillable_form_candidate(
            "Báo cáo tài chính năm 2026",
            "https://mof.gov.vn/bao-cao-2026.xlsx",
            "xlsx"
        ));
        assert!(!is_fillable_form_candidate(
            "Hướng dẫn kê khai thuế điện tử",
            "https://gdt.gov.vn/huong-dan-ke-khai.pdf",
            "pdf"
        ));
        assert!(!is_fillable_form_candidate(
            "Dự thảo Nghị định quy định xử phạt",
            "https://chinhphu.vn/du-thao-nghi-dinh-mau.pdf",
            "pdf"
        ));
        assert!(!is_fillable_form_candidate(
            "Dự thảo Tờ khai thuế",
            "https://gdt.gov.vn/du-thao-to-khai.docx",
            "docx"
        ));
        assert!(is_fillable_form_candidate(
            "Mẫu đơn đề nghị cấp phép",
            "https://moj.gov.vn/bieu-mau/mau-don.docx",
            "docx"
        ));

        let doc = DiscoveredFile {
            url: "https://gdt.gov.vn/to-khai-thue-gtgt.docx".to_string(),
            title: "Tờ khai thuế giá trị gia tăng mẫu 01/GTGT".to_string(),
            source_domain: "gdt.gov.vn".to_string(),
            ministry: "Bộ Tài chính - Tổng cục Thuế".to_string(),
            category: "Thuế & Tờ khai".to_string(),
            decree_number: None,
            file_ext: "docx".to_string(),
        };
        assert!(matches_custom_condition(&doc, ""));
        assert!(matches_custom_condition(&doc, "bảo hiểm, tờ khai thuế"));
        assert!(!matches_custom_condition(&doc, "bệnh viện, tuyển sinh"));
    }

    #[test]
    fn test_convert_and_sort_by_content_and_date() {
        use crate::converter::{
            classify_document_by_content, convert_and_sort_folder, extract_document_number,
            extract_release_date, DocPriorityCategory,
        };

        assert_eq!(
            classify_document_by_content(
                "CỘNG HÒA XÃ HỘI CHỦ NGHĨA VIỆT NAM\nTỜ KHAI ĐĂNG KÝ THUẾ\nHọ và tên: ............",
                "file_ngau_nhien.docx"
            ),
            DocPriorityCategory::BieuMauMauDon
        );
        assert_eq!(
            classify_document_by_content(
                "BỘ TÀI CHÍNH\nTHÔNG TƯ Số 80/2021/TT-BTC",
                "van_ban_1.docx"
            ),
            DocPriorityCategory::ThongTu
        );
        assert_eq!(
            classify_document_by_content(
                "THÔNG BÁO Về việc nộp hồ sơ\nHà Nội, ngày 05 tháng 11 năm 2025",
                "doc_2.docx"
            ),
            DocPriorityCategory::ThongBao
        );
        assert_eq!(
            classify_document_by_content(
                "CÔNG VĂN Số 1234/CV-VPCP V/v triển khai thực hiện",
                "doc_3.docx"
            ),
            DocPriorityCategory::CongVan
        );

        let (sort_key, display) =
            extract_release_date("Hà Nội, ngày 5 tháng 3 năm 2025", "abc.docx");
        assert_eq!(sort_key, "2025-03-05");
        assert_eq!(display, "05/03/2025");

        assert_eq!(
            extract_document_number(
                "BỘ TÀI CHÍNH\nTHÔNG TƯ Số: 80/2021/TT-BTC",
                "file.docx",
                DocPriorityCategory::ThongTu
            ),
            "Thông tư số 80/2021/TT-BTC"
        );

        let temp_dir = std::env::temp_dir().join("test_convert_txt_sort");
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();

        std::fs::write(
            temp_dir.join("doc_a.txt"),
            "CÔNG VĂN V/v hướng dẫn\nHà Nội, ngày 10 tháng 05 năm 2024\nNội dung công văn.",
        )
        .unwrap();
        std::fs::write(
            temp_dir.join("doc_b.txt"),
            "MẪU ĐƠN ĐỀ NGHỊ CẤP PHÉP\nNgày 01 tháng 02 năm 2025\nHọ và tên: ..........",
        )
        .unwrap();
        std::fs::write(
            temp_dir.join("tt_1.txt"),
            "BỘ TÀI CHÍNH\nTHÔNG TƯ Số: 80/2021/TT-BTC\nNgày 29 tháng 09 năm 2021\nPhần 1",
        )
        .unwrap();
        std::fs::write(
            temp_dir.join("tt_2.txt"),
            "THÔNG TƯ số 80/2021/tt-btc hướng dẫn thi hành\nNgày 29 tháng 09 năm 2021\nPhần 2",
        )
        .unwrap();

        let summary = convert_and_sort_folder(&temp_dir).unwrap();
        assert_eq!(summary.total_converted, 4);
        assert_eq!(summary.items[0].category_folder, "01_BieuMau_MauDon_VN");
        assert_eq!(
            summary.items[1].category_folder,
            "02_ThongTu/Thông tư số 80-2021-TT-BTC"
        );
        assert_eq!(
            summary.items[2].category_folder,
            "02_ThongTu/Thông tư số 80-2021-TT-BTC"
        );
        assert_eq!(summary.items[3].category_folder, "04_CongVan");
        assert!(PathBuf::from(&summary.master_dir)
            .join("_DANH_MUC_SAP_XEP.txt")
            .exists());

        // Chạy lại lần 2 không có file mới -> bỏ qua cả 4 tệp cũ
        let summary2 = convert_and_sort_folder(&temp_dir).unwrap();
        assert_eq!(summary2.total_converted, 0);
        assert_eq!(summary2.skipped_existing, 4);

        // Thêm 1 tệp mới cùng số Thông tư 80/2021/TT-BTC -> chỉ chuyển 1 tệp mới và xếp đúng vào folder tương ứng
        std::fs::write(
            temp_dir.join("tt_3.txt"),
            "THÔNG TƯ số 80/2021/TT-BTC biểu mẫu bổ sung\nNgày 30 tháng 09 năm 2021",
        )
        .unwrap();
        let summary3 = convert_and_sort_folder(&temp_dir).unwrap();
        assert_eq!(summary3.total_converted, 1);
        assert_eq!(summary3.skipped_existing, 4);
        assert_eq!(summary3.items[0].order, 5);
        assert_eq!(
            summary3.items[0].category_folder,
            "02_ThongTu/Thông tư số 80-2021-TT-BTC"
        );

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}

