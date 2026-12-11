use crate::config::{
    is_official_gov_domain, MAX_FORM_FILE_BYTES, REQUEST_TIMEOUT_SECS, USER_AGENT,
};
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, ACCEPT_LANGUAGE};
use reqwest::Client;
use std::time::Duration;
use url::Url;

#[derive(Clone)]
pub struct GovFetcher {
    client: Client,
    fallback_client: Client,
}

fn default_browser_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        ACCEPT,
        HeaderValue::from_static(
            "text/html,application/xhtml+xml,application/xml;q=0.9,application/pdf,*/*;q=0.8",
        ),
    );
    headers.insert(
        ACCEPT_LANGUAGE,
        HeaderValue::from_static("vi-VN,vi;q=0.9,en-US;q=0.8,en;q=0.7"),
    );
    headers
}

impl GovFetcher {
    pub fn new() -> Result<Self, String> {
        let headers = default_browser_headers();
        let client = Client::builder()
            .user_agent(USER_AGENT)
            .default_headers(headers.clone())
            .http1_only()
            .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .connect_timeout(Duration::from_secs(2))
            .pool_max_idle_per_host(32)
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .map_err(|e| format!("Không khởi tạo được HTTP client: {e}"))?;

        // Fallback cho các cổng .gov.vn dùng chứng chỉ TLS trung gian cũ/chưa hoàn chỉnh
        let fallback_client = Client::builder()
            .user_agent(USER_AGENT)
            .default_headers(headers)
            .http1_only()
            .danger_accept_invalid_certs(true)
            .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .connect_timeout(Duration::from_secs(2))
            .pool_max_idle_per_host(32)
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .map_err(|e| format!("Không khởi tạo được fallback HTTP client: {e}"))?;

        Ok(Self {
            client,
            fallback_client,
        })
    }

    async fn send_with_gov_fallback(&self, parsed: Url) -> Result<reqwest::Response, String> {
        let raw_url = parsed.to_string();
        match self.client.get(parsed.clone()).send().await {
            Ok(resp) => Ok(resp),
            Err(e) => {
                let err_str = e.to_string();
                let is_tls_or_conn = e.is_connect()
                    || err_str.to_ascii_lowercase().contains("certificate")
                    || err_str.to_ascii_lowercase().contains("tls")
                    || err_str.to_ascii_lowercase().contains("handshake");
                if is_tls_or_conn {
                    self.fallback_client
                        .get(parsed)
                        .send()
                        .await
                        .map_err(|e2| format!("Lỗi kết nối {raw_url}: {e2}"))
                } else {
                    Err(format!("Lỗi kết nối {raw_url}: {e}"))
                }
            }
        }
    }

    /// Kiểm tra URL có thuộc cổng thông tin chính thống của Nhà nước Việt Nam hay không.
    pub fn validate_official_url(raw_url: &str) -> Result<Url, String> {
        let parsed = Url::parse(raw_url).map_err(|e| format!("URL không hợp lệ: {e}"))?;
        if parsed.scheme() != "https" && parsed.scheme() != "http" {
            return Err("Chỉ hỗ trợ giao thức HTTP/HTTPS".to_string());
        }
        let host = parsed
            .host_str()
            .ok_or_else(|| "URL thiếu tên miền".to_string())?;

        if !is_official_gov_domain(host) {
            return Err(format!(
                "Từ chối truy cập tên miền không chính thống: {host}"
            ));
        }
        Ok(parsed)
    }

    /// Tải nội dung HTML từ trang chính thống.
    pub async fn fetch_html(&self, raw_url: &str) -> Result<(String, Url), String> {
        let parsed = Self::validate_official_url(raw_url)?;
        let resp = self.send_with_gov_fallback(parsed).await?;

        let final_url = resp.url().clone();
        if let Some(host) = final_url.host_str() {
            if !is_official_gov_domain(host) {
                return Err(format!(
                    "Chuyển hướng sang tên miền không chính thống: {host}"
                ));
            }
        }

        if !resp.status().is_success() {
            return Err(format!("HTTP {} tại {}", resp.status(), final_url));
        }

        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        if !content_type.is_empty()
            && !content_type.contains("text/html")
            && !content_type.contains("application/xhtml")
        {
            return Err(format!("Bỏ qua nội dung không phải HTML ({content_type})"));
        }

        let body = resp
            .text()
            .await
            .map_err(|e| format!("Lỗi đọc HTML từ {final_url}: {e}"))?;

        Ok((body, final_url))
    }

    /// Tải dữ liệu nhị phân của tệp biểu mẫu/văn bản từ trang chính thống.
    pub async fn download_file_bytes(&self, raw_url: &str) -> Result<Vec<u8>, String> {
        let parsed = Self::validate_official_url(raw_url)?;
        let resp = self.send_with_gov_fallback(parsed).await?;

        let final_url = resp.url().clone();
        if let Some(host) = final_url.host_str() {
            if !is_official_gov_domain(host) {
                return Err(format!(
                    "Chuyển hướng tải tệp sang tên miền không chính thống: {host}"
                ));
            }
        }

        if !resp.status().is_success() {
            return Err(format!("HTTP {} khi tải {}", resp.status(), final_url));
        }

        // Giới hạn kích thước tệp tối đa theo MAX_FORM_FILE_BYTES (3 MB) để tránh tải văn bản dài
        if let Some(len) = resp.content_length() {
            if len as usize > MAX_FORM_FILE_BYTES {
                return Err(format!(
                    "Bỏ qua tệp quá lớn ({:.1} MB > {:.1} MB, dấu hiệu văn bản dài)",
                    len as f64 / (1024.0 * 1024.0),
                    MAX_FORM_FILE_BYTES as f64 / (1024.0 * 1024.0)
                ));
            }
        }

        let bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("Lỗi đọc dữ liệu tệp {final_url}: {e}"))?;

        Ok(bytes.to_vec())
    }
}

