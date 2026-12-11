use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Success,
    Warn,
    Error,
}

impl LogLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            LogLevel::Info => "INFO",
            LogLevel::Success => "OK",
            LogLevel::Warn => "WARN",
            LogLevel::Error => "ERR",
        }
    }
}

#[derive(Debug, Clone)]
pub struct LogEntry {
    pub timestamp: String,
    pub level: LogLevel,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceCategoryFilter {
    All,
    GovernmentDecrees,
    FinanceTax,
    JusticeAdmin,
    HealthHospital,
    Education,
    PublicServices,
}

impl SourceCategoryFilter {
    pub fn all_variants() -> &'static [SourceCategoryFilter] {
        &[
            SourceCategoryFilter::All,
            SourceCategoryFilter::GovernmentDecrees,
            SourceCategoryFilter::FinanceTax,
            SourceCategoryFilter::JusticeAdmin,
            SourceCategoryFilter::HealthHospital,
            SourceCategoryFilter::Education,
            SourceCategoryFilter::PublicServices,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            SourceCategoryFilter::All => "Tất cả bộ ban ngành",
            SourceCategoryFilter::GovernmentDecrees => "Chính phủ (Nghị định, Công văn, Quyết định)",
            SourceCategoryFilter::FinanceTax => "Bộ Tài chính - Tổng cục Thuế (Thuế)",
            SourceCategoryFilter::JusticeAdmin => "Bộ Tư pháp (Hành chính, Pháp luật)",
            SourceCategoryFilter::HealthHospital => "Bộ Y tế (Bệnh viện, Y tế)",
            SourceCategoryFilter::Education => "Bộ Giáo dục & Đào tạo (Giáo dục)",
            SourceCategoryFilter::PublicServices => "Cổng Dịch vụ công Quốc gia",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CrawlSource {
    pub name: String,
    pub url: String,
    pub default_ministry: String,
    pub default_category: String,
    pub filter_group: SourceCategoryFilter,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowedFileTypes {
    pub pdf: bool,
    pub docx: bool,
    pub doc: bool,
    pub xlsx: bool,
    pub xls: bool,
}

impl Default for AllowedFileTypes {
    fn default() -> Self {
        Self {
            pdf: true,
            docx: true,
            doc: true,
            xlsx: true,
            xls: true,
        }
    }
}

impl AllowedFileTypes {
    pub fn allows(&self, ext: &str) -> bool {
        match ext.to_ascii_lowercase().as_str() {
            "pdf" => self.pdf,
            "docx" => self.docx,
            "doc" => self.doc,
            "xlsx" => self.xlsx,
            "xls" => self.xls,
            _ => false,
        }
    }

    pub fn any_selected(&self) -> bool {
        self.pdf || self.docx || self.doc || self.xlsx || self.xls
    }

    pub fn selected_labels(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.pdf {
            out.push("PDF");
        }
        if self.docx {
            out.push("DOCX");
        }
        if self.doc {
            out.push("DOC");
        }
        if self.xlsx {
            out.push("XLSX");
        }
        if self.xls {
            out.push("XLS");
        }
        out
    }

    pub fn to_setting_string(&self) -> String {
        self.selected_labels().join(",")
    }

    pub fn from_setting_string(raw: &str) -> Self {
        let upper = raw.to_ascii_uppercase();
        let tokens: Vec<&str> = upper.split(',').map(|s| s.trim()).collect();
        let parsed = Self {
            pdf: tokens.contains(&"PDF"),
            docx: tokens.contains(&"DOCX"),
            doc: tokens.contains(&"DOC"),
            xlsx: tokens.contains(&"XLSX"),
            xls: tokens.contains(&"XLS"),
        };
        if parsed.any_selected() {
            parsed
        } else {
            Self::default()
        }
    }
}

#[derive(Debug, Clone)]
pub struct CrawlConfig {
    pub output_dir: PathBuf,
    pub max_files: usize,
    pub category_filter: SourceCategoryFilter,
    pub allowed_types: AllowedFileTypes,
    pub custom_condition: String,
}

#[derive(Debug, Clone)]
pub struct DiscoveredFile {
    pub url: String,
    pub title: String,
    pub source_domain: String,
    pub ministry: String,
    pub category: String,
    pub decree_number: Option<String>,
    pub file_ext: String,
}

#[derive(Debug, Clone)]
pub struct DocumentRecord {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub source_domain: String,
    pub ministry: String,
    pub category: String,
    pub decree_number: String,
    pub file_name: String,
    pub file_ext: String,
    pub file_path: String,
    pub sha256: String,
    pub file_size: i64,
    pub inspection_status: String,
    pub crawled_at: String,
}

#[derive(Debug, Clone)]
pub struct InspectionStepResult {
    pub step_name: &'static str,
    pub passed: bool,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct InspectionReport {
    pub passed: bool,
    pub steps: Vec<InspectionStepResult>,
    pub failure_reason: Option<String>,
    pub summary: String,
}

#[derive(Debug, Clone, Default)]
pub struct CrawlStats {
    pub downloaded: usize,
    pub skipped_duplicate: usize,
    pub rejected_invalid: usize,
    pub failed: usize,
    pub pages_scanned: usize,
}

#[derive(Debug, Clone)]
pub enum CrawlerEvent {
    Log(LogEntry),
    Stats(CrawlStats),
    DocumentSaved(DocumentRecord),
    Finished { stopped_by_user: bool },
}

