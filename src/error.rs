use thiserror::Error;

pub type AppResult<T> = Result<T, AppError>;

#[derive(Debug, Clone, Error)]
pub enum AppError {
    #[error("参数无效：{0}")]
    InvalidInput(String),

    #[error("祈愿链接（authkey）无效或已过期，请在游戏中重新打开历史祈愿页面后重试（返回码 {code}：{msg}）")]
    AuthKeyExpired { code: i32, msg: String },

    #[error("服务器返回错误（返回码 {code}）：{msg}")]
    Api { code: i32, msg: String },

    #[error("HTTP 请求失败：{0}")]
    Network(String),

    #[error("数据库错误：{0}")]
    Database(String),

    #[error("文件读写失败：{0}")]
    Io(String),

    #[error("数据解析失败：{0}")]
    Parse(String),

    #[error("操作被取消")]
    Cancelled,
}

impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        AppError::Io(e.to_string())
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(e: rusqlite::Error) -> Self {
        AppError::Database(e.to_string())
    }
}

impl From<reqwest::Error> for AppError {
    fn from(e: reqwest::Error) -> Self {
        AppError::Network(e.to_string())
    }
}

impl From<serde_json::Error> for AppError {
    fn from(e: serde_json::Error) -> Self {
        AppError::Parse(e.to_string())
    }
}
