//! Registering servers: what the user enters and what is told back.

use std::error::Error;

use bookwall_core::remote::{Remote, RemoteError};
use bookwall_core::server::{Auth, CertificatePolicy, InvalidServer, Server, ServerProfile};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AuthChoice {
    #[default]
    None,
    Basic,
    Bearer,
}

impl AuthChoice {
    pub(super) const ALL: [Self; 3] = [Self::None, Self::Basic, Self::Bearer];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::None => "なし",
            Self::Basic => "Basic 認証",
            Self::Bearer => "API トークン",
        }
    }
}

/// What the user entered for a server.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ServerForm {
    pub name: String,
    pub url: String,
    pub auth: AuthChoice,
    pub username: String,
    /// The password or token. `None` keeps the one stored for the server being edited.
    pub secret: Option<String>,
    pub certificates: CertificatePolicy,
    /// Open the catalog of this server when the library starts.
    pub auto_connect: bool,
}

impl ServerForm {
    /// The form that shows `server` for editing. Its secret is not read back.
    #[must_use]
    pub fn of(server: &Server) -> Self {
        let profile = &server.profile;
        let (auth, username) = match profile.auth() {
            Auth::None => (AuthChoice::None, String::new()),
            Auth::Basic { username } => (AuthChoice::Basic, username.clone()),
            Auth::Bearer => (AuthChoice::Bearer, String::new()),
        };
        Self {
            name: profile.name().to_owned(),
            url: profile.base_url().to_string(),
            auth,
            username,
            secret: None,
            certificates: profile.certificates(),
            auto_connect: false,
        }
    }

    pub(super) fn profile(&self) -> Result<ServerProfile, InvalidServer> {
        let auth = match self.auth {
            AuthChoice::None => Auth::None,
            AuthChoice::Basic => Auth::Basic {
                username: self.username.clone(),
            },
            AuthChoice::Bearer => Auth::Bearer,
        };
        ServerProfile::new(&self.name, &self.url, auth, self.certificates)
    }
}

/// Whether the server in the editor could be reached.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Connection {
    #[default]
    Untested,
    Testing,
    /// The server answered with its root feed, which has this title.
    Reachable {
        title: String,
    },
    Failed(String),
}

/// Fetches the root feed of a server to see that it can be used; returns the feed's title.
pub(super) fn probe(profile: &ServerProfile, secret: Option<&str>) -> Result<String, RemoteError> {
    let feed = Remote::new(profile, secret)?.feed(profile.base_url())?;
    Ok(feed.title)
}

pub(super) fn describe_invalid(error: &InvalidServer) -> &'static str {
    match error {
        InvalidServer::EmptyName => "名前を入力してください",
        InvalidServer::Url(_) => "URL の形式が正しくありません",
        InvalidServer::Scheme => "http または https の URL を入力してください",
        InvalidServer::EmptyUsername => "ユーザー名を入力してください",
    }
}

pub(super) fn describe_remote(error: &RemoteError) -> String {
    match error {
        RemoteError::Unauthorized => {
            "認証に失敗しました。ユーザー名とパスワード (トークン) を確認してください".to_owned()
        }
        RemoteError::Status(status) => format!("サーバーがエラーを返しました (HTTP {status})"),
        RemoteError::Timeout => "サーバーから応答がありません".to_owned(),
        RemoteError::Connect(_) => format!("サーバーに接続できません: {}", root_cause(error)),
        RemoteError::Transport(_) => format!("通信に失敗しました: {}", root_cause(error)),
        RemoteError::Feed(_) => "OPDS フィードではない応答が返りました".to_owned(),
        RemoteError::Answer(_) => "サーバーの応答を解釈できませんでした".to_owned(),
        RemoteError::Store(_) => "ダウンロードした内容を保存できませんでした".to_owned(),
        RemoteError::TooLarge { limit } => {
            format!("サーバーの応答が大きすぎます ({} MiB 超)", limit >> 20)
        }
    }
}

/// The innermost cause, which names the actual problem, such as a certificate that is not trusted.
fn root_cause(error: &dyn Error) -> String {
    let mut cause = error;
    while let Some(source) = cause.source() {
        cause = source;
    }
    cause.to_string()
}
