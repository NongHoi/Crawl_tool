use crate::models::{CrawlSource, SourceCategoryFilter};

pub const APP_NAME: &str = "GovForm Crawler VN — Thu thập Biểu mẫu & Văn bản Chính thống";
pub const DB_FILENAME: &str = "gov_crawler.db";
pub const MAX_CRAWL_DEPTH: usize = 6;
pub const MAX_PAGES_PER_SOURCE: usize = 1000;
pub const MAX_FORM_FILE_BYTES: usize = 1_500_000;
pub const MAX_FORM_PDF_PAGES: usize = 8;
pub const REQUEST_TIMEOUT_SECS: u64 = 5;
pub const CRAWL_CONCURRENCY: usize = 48;
pub const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Danh sách tên miền chính thống của Chính phủ và các Bộ, Ban, Ngành Việt Nam được phép truy vấn.
pub const OFFICIAL_ALLOWED_DOMAINS: &[&str] = &[
    "chinhphu.vn",
    "vanban.chinhphu.vn",
    "datafiles.chinhphu.vn",
    "dichvucong.gov.vn",
    "vbpl.vn",
    "gdt.gov.vn",
    "thuedientu.gdt.gov.vn",
    "mof.gov.vn",
    "moj.gov.vn",
    "moh.gov.vn",
    "moet.gov.vn",
    "molisa.gov.vn",
    "moha.gov.vn",
    "mic.gov.vn",
    "moit.gov.vn",
    "mpi.gov.vn",
    "monre.gov.vn",
    "mard.gov.vn",
    "mt.gov.vn",
    "most.gov.vn",
    "bvhttdl.gov.vn",
    "moc.gov.vn",
    "mod.gov.vn",
    "mps.gov.vn",
    "sbv.gov.vn",
    "baohiemxahoi.gov.vn",
    "customs.gov.vn",
];

/// Kiểm tra tên miền có thuộc cổng thông tin chính thống của Nhà nước Việt Nam hay không.
pub fn is_official_gov_domain(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    if h.ends_with(".gov.vn") || h == "vbpl.vn" || h.ends_with(".vbpl.vn") {
        return true;
    }
    OFFICIAL_ALLOWED_DOMAINS
        .iter()
        .any(|&d| h == d || h.ends_with(&format!(".{d}")))
}

/// Danh sách nguồn dữ liệu chính thống ưu tiên các cổng biểu mẫu, tờ khai, thủ tục hành chính.
pub fn default_crawl_sources() -> Vec<CrawlSource> {
    vec![
        CrawlSource {
            name: "Cổng Dịch vụ công Quốc gia - Thủ tục & Biểu mẫu".to_string(),
            url: "https://dichvucong.gov.vn".to_string(),
            default_ministry: "Văn phòng Chính phủ - Cổng DVC Quốc gia".to_string(),
            default_category: "Biểu mẫu & Thủ tục Hành chính".to_string(),
            filter_group: SourceCategoryFilter::PublicServices,
        },
        CrawlSource {
            name: "Tổng cục Thuế - Tờ khai & Biểu mẫu Thuế".to_string(),
            url: "https://www.gdt.gov.vn/wps/portal".to_string(),
            default_ministry: "Bộ Tài chính - Tổng cục Thuế".to_string(),
            default_category: "Thuế & Tờ khai".to_string(),
            filter_group: SourceCategoryFilter::FinanceTax,
        },
        CrawlSource {
            name: "Thuế điện tử - Tổng cục Thuế".to_string(),
            url: "https://thuedientu.gdt.gov.vn".to_string(),
            default_ministry: "Bộ Tài chính - Tổng cục Thuế".to_string(),
            default_category: "Thuế & Tờ khai".to_string(),
            filter_group: SourceCategoryFilter::FinanceTax,
        },
        CrawlSource {
            name: "Bộ Tài chính - Biểu mẫu & Tờ khai".to_string(),
            url: "https://mof.gov.vn".to_string(),
            default_ministry: "Bộ Tài chính".to_string(),
            default_category: "Biểu mẫu Tài chính".to_string(),
            filter_group: SourceCategoryFilter::FinanceTax,
        },
        CrawlSource {
            name: "Tổng cục Hải quan - Biểu mẫu Hải quan".to_string(),
            url: "https://www.customs.gov.vn".to_string(),
            default_ministry: "Bộ Tài chính - Tổng cục Hải quan".to_string(),
            default_category: "Biểu mẫu Hải quan".to_string(),
            filter_group: SourceCategoryFilter::FinanceTax,
        },
        CrawlSource {
            name: "Bảo hiểm Xã hội Việt Nam - Mẫu biểu hồ sơ".to_string(),
            url: "https://baohiemxahoi.gov.vn/noidung/bieumau/Pages/default.aspx".to_string(),
            default_ministry: "Bảo hiểm Xã hội Việt Nam".to_string(),
            default_category: "Biểu mẫu BHXH".to_string(),
            filter_group: SourceCategoryFilter::PublicServices,
        },
        CrawlSource {
            name: "Bảo hiểm Xã hội Việt Nam - Trang chủ".to_string(),
            url: "https://baohiemxahoi.gov.vn".to_string(),
            default_ministry: "Bảo hiểm Xã hội Việt Nam".to_string(),
            default_category: "Biểu mẫu BHXH".to_string(),
            filter_group: SourceCategoryFilter::PublicServices,
        },
        CrawlSource {
            name: "Bộ Tư pháp - Biểu mẫu & Thủ tục hành chính".to_string(),
            url: "https://moj.gov.vn".to_string(),
            default_ministry: "Bộ Tư pháp".to_string(),
            default_category: "Hành chính & Biểu mẫu".to_string(),
            filter_group: SourceCategoryFilter::JusticeAdmin,
        },
        CrawlSource {
            name: "Bộ Y tế - Biểu mẫu Y tế & Bệnh viện".to_string(),
            url: "https://moh.gov.vn".to_string(),
            default_ministry: "Bộ Y tế".to_string(),
            default_category: "Bệnh viện & Y tế".to_string(),
            filter_group: SourceCategoryFilter::HealthHospital,
        },
        CrawlSource {
            name: "Bộ Giáo dục và Đào tạo - Mẫu đơn & Biểu mẫu".to_string(),
            url: "https://moet.gov.vn".to_string(),
            default_ministry: "Bộ Giáo dục và Đào tạo".to_string(),
            default_category: "Giáo dục & Đào tạo".to_string(),
            filter_group: SourceCategoryFilter::Education,
        },
        CrawlSource {
            name: "Bộ Lao động - Thương binh và Xã hội".to_string(),
            url: "https://molisa.gov.vn".to_string(),
            default_ministry: "Bộ Lao động - Thương binh và Xã hội".to_string(),
            default_category: "Lao động & Chính sách".to_string(),
            filter_group: SourceCategoryFilter::PublicServices,
        },
        CrawlSource {
            name: "Bộ Nội vụ - Biểu mẫu Hành chính công".to_string(),
            url: "https://moha.gov.vn".to_string(),
            default_ministry: "Bộ Nội vụ".to_string(),
            default_category: "Hành chính & Biểu mẫu".to_string(),
            filter_group: SourceCategoryFilter::JusticeAdmin,
        },
    ]
}

/// Nguồn mở rộng bổ sung khi cần tìm thêm biểu mẫu để đủ số lượng yêu cầu.
pub fn extra_form_sources() -> Vec<CrawlSource> {
    vec![
        CrawlSource {
            name: "Bộ Kế hoạch và Đầu tư - Mẫu hồ sơ doanh nghiệp".to_string(),
            url: "https://www.mpi.gov.vn".to_string(),
            default_ministry: "Bộ Kế hoạch và Đầu tư".to_string(),
            default_category: "Đăng ký Kinh doanh & Đầu tư".to_string(),
            filter_group: SourceCategoryFilter::PublicServices,
        },
        CrawlSource {
            name: "Bộ Công Thương - Biểu mẫu Thương mại".to_string(),
            url: "https://moit.gov.vn".to_string(),
            default_ministry: "Bộ Công Thương".to_string(),
            default_category: "Công Thương & Biểu mẫu".to_string(),
            filter_group: SourceCategoryFilter::PublicServices,
        },
        CrawlSource {
            name: "Bộ Tài nguyên và Môi trường - Mẫu đơn đất đai".to_string(),
            url: "https://monre.gov.vn".to_string(),
            default_ministry: "Bộ Tài nguyên và Môi trường".to_string(),
            default_category: "Đất đai & Môi trường".to_string(),
            filter_group: SourceCategoryFilter::PublicServices,
        },
        CrawlSource {
            name: "Bộ Xây dựng - Biểu mẫu Xây dựng".to_string(),
            url: "https://moc.gov.vn".to_string(),
            default_ministry: "Bộ Xây dựng".to_string(),
            default_category: "Xây dựng & Biểu mẫu".to_string(),
            filter_group: SourceCategoryFilter::PublicServices,
        },
        CrawlSource {
            name: "Bộ Y tế - Cổng Dịch vụ công".to_string(),
            url: "https://dichvucong.moh.gov.vn".to_string(),
            default_ministry: "Bộ Y tế".to_string(),
            default_category: "Biểu mẫu Y tế".to_string(),
            filter_group: SourceCategoryFilter::HealthHospital,
        },
        CrawlSource {
            name: "Bộ Tư pháp - Hệ thống Biểu mẫu".to_string(),
            url: "https://moj.gov.vn/qt/Pages/default.aspx".to_string(),
            default_ministry: "Bộ Tư pháp".to_string(),
            default_category: "Hành chính & Biểu mẫu".to_string(),
            filter_group: SourceCategoryFilter::JusticeAdmin,
        },
    ]
}

/// Suy luận Bộ / Cơ quan ban hành từ tên miền và mã ký hiệu văn bản / tiêu đề.
pub fn infer_ministry(domain: &str, title_or_filename: &str, fallback: &str) -> String {
    let upper = title_or_filename.to_ascii_uppercase();
    let d = domain.to_ascii_lowercase();

    // Kiểm tra ký hiệu cơ quan ban hành trong số hiệu văn bản hoặc tên tệp
    if upper.contains("NĐ-CP") || upper.contains("ND-CP") || upper.contains("NQ-CP") {
        return "Chính phủ".to_string();
    }
    if upper.contains("QĐ-TTG") || upper.contains("QDTTG") || upper.contains("CĐ-TTG") || upper.contains("CDTTG") || upper.contains("CT-TTG") {
        return "Thủ tướng Chính phủ".to_string();
    }
    if upper.contains("VPCP") {
        return "Văn phòng Chính phủ".to_string();
    }
    if upper.contains("-BTC") || upper.contains("_BTC") || upper.contains("TCT") || d.contains("gdt.gov.vn") || d.contains("mof.gov.vn") {
        if d.contains("gdt.gov.vn") || upper.contains("TCT") {
            return "Bộ Tài chính - Tổng cục Thuế".to_string();
        }
        return "Bộ Tài chính".to_string();
    }
    if upper.contains("-BYT") || upper.contains("_BYT") || d.contains("moh.gov.vn") {
        return "Bộ Y tế".to_string();
    }
    if upper.contains("-BGDĐT") || upper.contains("-BGDDT") || d.contains("moet.gov.vn") {
        return "Bộ Giáo dục và Đào tạo".to_string();
    }
    if upper.contains("-BTP") || upper.contains("_BTP") || d.contains("moj.gov.vn") {
        return "Bộ Tư pháp".to_string();
    }
    if upper.contains("-BQP") || upper.contains("_BQP") || d.contains("mod.gov.vn") {
        return "Bộ Quốc phòng".to_string();
    }
    if upper.contains("-BCA") || upper.contains("_BCA") || d.contains("mps.gov.vn") {
        return "Bộ Công an".to_string();
    }
    if upper.contains("-BXD") || upper.contains("_BXD") || d.contains("moc.gov.vn") {
        return "Bộ Xây dựng".to_string();
    }
    if upper.contains("-BVHTTDL") || upper.contains("_BVHTTDL") || d.contains("bvhttdl.gov.vn") {
        return "Bộ Văn hóa, Thể thao và Du lịch".to_string();
    }
    if upper.contains("-BNV") || upper.contains("_BNV") || d.contains("moha.gov.vn") {
        return "Bộ Nội vụ".to_string();
    }
    if upper.contains("-BCT") || upper.contains("_BCT") || d.contains("moit.gov.vn") {
        return "Bộ Công Thương".to_string();
    }
    if upper.contains("-BGTVT") || d.contains("_BGTVT") || d.contains("mt.gov.vn") {
        return "Bộ Giao thông vận tải".to_string();
    }
    if upper.contains("-BTNMT") || upper.contains("_BTNMT") || d.contains("monre.gov.vn") {
        return "Bộ Tài nguyên và Môi trường".to_string();
    }
    if upper.contains("-BNN") || d.contains("mard.gov.vn") {
        return "Bộ Nông nghiệp và Phát triển nông thôn".to_string();
    }
    if upper.contains("-BKHCN") || d.contains("most.gov.vn") {
        return "Bộ Khoa học và Công nghệ".to_string();
    }
    if upper.contains("-BTTTT") || d.contains("mic.gov.vn") {
        return "Bộ Thông tin và Truyền thông".to_string();
    }
    if upper.contains("-BLĐTBXH") || upper.contains("-BLDTBXH") || d.contains("molisa.gov.vn") {
        return "Bộ Lao động - Thương binh và Xã hội".to_string();
    }
    if upper.contains("-NHNN") || d.contains("sbv.gov.vn") {
        return "Ngân hàng Nhà nước Việt Nam".to_string();
    }

    fallback.to_string()
}

