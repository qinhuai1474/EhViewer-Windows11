//! Exception classification ported from SXJ's exception model.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum EhError {
    #[error("下载磁盘空间不足")]
    StorageFull,
    /// The site returned HTTP 509 (bandwidth exceeded for anonymous users).
    #[error("流量额度已用尽（509），请稍后再试")]
    BandwidthExceeded,
    #[error("访问被拒绝（HTTP {0}），请检查登录状态或站点权限")]
    Denied(u16),
    #[error("请求过于频繁，请稍后再试（429）")]
    Limited,
    #[error("站点暂时限制访问，请等待限制解除")]
    Banned(Option<u64>),
    #[error("站点访问暂停中，请等待倒计时结束")]
    Cooling,
    #[error("HTTP {0}，未取得所请求的页面")]
    Http(u16),
    /// The gallery has been removed / is offensive.
    #[error("该画廊不存在或已被移除")]
    GalleryNotFound,
    /// The server requires a (proper) cookie / captcha.
    #[error("{0}")]
    Validation(String),
    /// The list is empty (no hits found).
    #[error("没有结果")]
    EmptyList,
    /// HTML/JSON could not be parsed into the expected structure.
    #[error("解析失败：{0}")]
    Parse(String),
    /// A network-level failure (timeout, connection, TLS).
    #[error("网络错误：{0}")]
    Network(String),
    /// Any other internal error.
    #[error("内部错误：{0}")]
    Internal(String),
}

impl EhError {
    pub fn status(code: u16) -> Option<Self> {
        match code {
            200..=299 => None,
            401 | 403 => Some(Self::Denied(code)),
            429 => Some(Self::Limited),
            509 => Some(Self::BandwidthExceeded),
            502..=504 => Some(Self::Network(format!("HTTP {code}"))),
            _ => Some(Self::Http(code)),
        }
    }

    pub fn restriction(&self) -> Option<&'static str> {
        match self {
            Self::Denied(401) => Some("登录失效，请重新登录"),
            Self::Denied(_) => Some("访问被拒绝，请检查站点权限"),
            Self::Limited => Some("请求过于频繁"),
            Self::Banned(_) | Self::Cooling => Some("站点暂时限制访问"),
            Self::BandwidthExceeded => Some("流量额度已用尽"),
            Self::Validation(_) => Some("站点要求验证"),
            _ => None,
        }
    }

    pub fn classify(body: &str) -> Option<Self> {
        if let Some(error) = super::cooldown::ban(body) { return Some(error); }
        let lower = body.to_ascii_lowercase();
        let short = body.len() < 8192 && !lower.contains("var gid ") && !lower.contains("/g/");
        if lower.contains("cf-chl-")
            || lower.contains("/cdn-cgi/challenge-platform/") && lower.contains("challenge-form")
            || lower.contains("<title>just a moment")
            || (short
                && (lower.contains("just a moment...")
                    || lower.contains("<center>cloudflare</center>")
                    || lower.trim() == "error code: 1010"))
        {
            Some(Self::Validation("站点要求验证或拒绝当前客户端".into()))
        } else if short
            && (lower.contains("too many requests") || lower.contains("rate limit exceeded"))
        {
            Some(Self::Limited)
        } else if short
            && (lower.contains("bandwidth limit exceeded")
                || lower.contains("bandwidth exceeded")
                || lower.contains("you have exceeded your image viewing limits"))
        {
            Some(Self::BandwidthExceeded)
        } else if short && (lower.contains("this gallery has been removed")
            || lower.contains("this image belongs to is not available")
            || lower.contains("the artist has requested that this gallery be pining")
            || lower.contains("<title>offensive content")) {
            Some(Self::GalleryNotFound)
        } else {
            None
        }
    }

    /// Only transient network failures may be retried automatically.
    pub fn is_transient(&self) -> bool {
        matches!(self, Self::Network(_))
    }
}

pub type EhResult<T> = Result<T, EhError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_cloudflare_400_lowercase() {
        let body = "<html><head><title>400 Bad Request</title></head><body><h1>400 Bad Request</h1><hr><center>cloudflare</center></body></html>";
        assert!(matches!(
            EhError::classify(body),
            Some(EhError::Validation(_))
        ));
    }

    #[test]
    fn classify_cloudflare_challenge() {
        let body = "<html><body>Just a moment...</body></html>";
        assert!(matches!(
            EhError::classify(body),
            Some(EhError::Validation(_))
        ));
    }

    #[test]
    fn classify_normal_body_none() {
        assert!(EhError::classify("<html>Powered by Cloudflare</html>").is_none());
        assert!(EhError::classify("var gid = 1; Too many requests").is_none());
        for body in [
            "Just a moment...",
            "Your IP address has been temporarily banned",
            "Too many requests",
            "509 Bandwidth Limit Exceeded",
            "error code: 1010",
        ] {
            let error = EhError::classify(body).unwrap();
            assert!(error.restriction().is_some() && !error.is_transient());
        }
        assert!(EhError::classify("<html>normal page</html>").is_none());
    }
}
