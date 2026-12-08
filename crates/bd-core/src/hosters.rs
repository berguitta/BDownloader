//! Hoster support: recognise hoster links, check them, and turn them into
//! direct links through a debrid service, the hoster's official premium API,
//! or the free mode of the site (wait timers, captchas handed to the user).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde_json::Value;
use url::Url;

use crate::accounts::{service, Account, ServiceKind, SERVICES};
use crate::free::{self, FreeError, PageInfo};
use crate::task::{ControlSlot, LinkResolver, Resolved};

const AGENT: &str = "BDownloader";

/// How the free mode of a hoster works.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Free {
    /// Implemented flow without captcha in the usual case.
    OneFichier,
    XFileSharing,
    MediaFire,
    Gofile,
    GoogleDrive,
    Krakenfiles,
    FuckingFast,
    Pixeldrain,
    Dropbox,
    /// No flow written for this site yet: an XFileSharing page is handled
    /// as one, a direct file is downloaded, anything else is handed to the
    /// browser. Listing the site still gets its links caught, checked and
    /// sent to debrid services.
    Auto,
    /// The site always asks for a captcha or uses encryption: the page is
    /// opened in the browser (or a debrid/premium account is used).
    Browser,
}

/// Known file hosters: (name, domains, free mode).
pub const HOSTERS: &[(&str, &[&str], Free)] = &[
    (
        "1fichier",
        &[
            "1fichier.com",
            "alterupload.com",
            "cjoint.net",
            "desfichiers.com",
            "dfichiers.com",
            "megadl.fr",
            "mesfichiers.org",
            "piecejointe.net",
            "pjointe.com",
            "tenvoi.com",
            "dl4free.com",
        ],
        Free::OneFichier,
    ),
    ("Rapidgator", &["rapidgator.net", "rapidgator.asia", "rg.to"], Free::Browser),
    (
        "Turbobit",
        &[
            "turbobit.net",
            "turbobit.cc",
            "turbo.to",
            "turb.to",
            "turbobit.pw",
            "trbbt.net",
            "turbobit.cloud",
            "turbobit5.net",
            "turbobita.net",
            "turbobif.com",
            "torbobit.net",
            "trbt.cc",
            "turb.cc",
            "tbit.to",
            "wayupload.com",
        ],
        Free::Browser,
    ),
    ("Nitroflare", &["nitroflare.com", "nitro.download"], Free::Browser),
    ("Uploaded", &["uploaded.net", "uploaded.to", "ul.to"], Free::Browser),
    ("Hitfile", &["hitfile.net", "hil.to", "hitf.cc", "hitf.to", "htfl.net"], Free::Browser),
    ("Mega", &["mega.nz", "mega.co.nz", "mega.io"], Free::Browser),
    (
        "Uptobox",
        &["uptobox.com", "uptobox.eu", "uptostream.com", "uptobox.fr", "uptostream.eu", "uptostream.fr"],
        Free::Browser,
    ),
    ("Fileboom", &["fileboom.me", "fboom.me"], Free::Browser),
    ("Keep2Share", &["k2s.cc", "keep2share.cc", "keep2s.cc", "k2share.cc"], Free::Browser),
    ("Tezfiles", &["tezfiles.com"], Free::Browser),
    ("Filefactory", &["filefactory.com"], Free::Browser),
    ("Wupfile", &["wupfile.com"], Free::XFileSharing),
    ("DataNodes", &["datanodes.to"], Free::XFileSharing),
    ("Filekeeper", &["filekeeper.net"], Free::XFileSharing),
    ("Nelion", &["nelion.me"], Free::XFileSharing),
    ("DDownload", &["ddownload.com", "ddl.to"], Free::XFileSharing),
    (
        "Katfile",
        &["katfile.com", "katfile.cloud", "katfile.co", "katfile.online", "katfile.space", "katfile.vip", "katfile.ws"],
        Free::XFileSharing,
    ),
    ("Uploady", &["uploady.io", "uploady.to"], Free::XFileSharing),
    ("Dailyuploads", &["dailyuploads.net", "dailyupload.io", "dailyuploads.io", "dailyuploads.im"], Free::XFileSharing),
    ("Hexupload", &["hexupload.net", "hexload.com"], Free::XFileSharing),
    ("Uploadrar", &["uploadrar.com", "uploadrar.net"], Free::XFileSharing),
    ("Usersdrive", &["usersdrive.com"], Free::XFileSharing),
    ("Mexashare", &["mexa.sh", "mexashare.com"], Free::XFileSharing),
    ("Drop.download", &["drop.download"], Free::XFileSharing),
    (
        "Clicknupload",
        &[
            "clicknupload.click",
            "clicknupload.to",
            "clicknupload.org",
            "clicknupload.cc",
            "clicknupload.co",
            "clicknupload.com",
            "clicknupload.download",
            "clicknupload.link",
            "clicknupload.me",
            "clicknupload.one",
            "clicknupload.online",
            "clicknupload.space",
            "clicknupload.xyz",
            "clickndownload.click",
            "clickndownload.link",
            "clickndownload.name",
            "clickndownload.org",
            "clickndownload.space",
            "clickndownload.xyz",
        ],
        Free::XFileSharing,
    ),
    ("Filerio", &["filerio.in", "filerio.com"], Free::XFileSharing),
    ("Send.cm", &["send.cm", "send.now", "tusfiles.com", "tusfiles.net"], Free::XFileSharing),
    ("File-upload", &["file-upload.org", "file-upload.com"], Free::XFileSharing),
    ("Upload-4ever", &["upload-4ever.com"], Free::XFileSharing),
    ("Worldbytez", &["worldbytez.com", "worldbytez.net", "worldbytez.xyz"], Free::XFileSharing),
    ("Frdl", &["frdl.io", "frdl.to"], Free::XFileSharing),
    ("Uploadev", &["uploadev.org"], Free::XFileSharing),
    ("Filespace", &["filespace.com"], Free::XFileSharing),
    ("Rapidcloud", &["rapidcloud.cc"], Free::XFileSharing),
    ("Up-load", &["up-load.io"], Free::XFileSharing),
    ("Userload", &["userload.co"], Free::XFileSharing),
    ("Vidoza", &["vidoza.net", "vidoza.co", "vidoza.org"], Free::XFileSharing),
    ("Filefox", &["filefox.cc"], Free::XFileSharing),
    ("Isra.cloud", &["isra.cloud"], Free::XFileSharing),
    ("Fikper", &["fikper.com"], Free::Browser),
    ("Mediafire", &["mediafire.com"], Free::MediaFire),
    ("Gofile", &["gofile.io"], Free::Gofile),
    ("Google Drive", &["drive.google.com", "drive.usercontent.google.com"], Free::GoogleDrive),
    ("Krakenfiles", &["krakenfiles.com"], Free::Krakenfiles),
    ("FuckingFast", &["fuckingfast.co"], Free::FuckingFast),
    ("Pixeldrain", &["pixeldrain.com", "pixeldra.in"], Free::Pixeldrain),
    ("Dropbox", &["dropbox.com"], Free::Dropbox),
    ("OneDrive", &["onedrive.live.com", "1drv.ms"], Free::Browser),
    ("Box", &["box.com", "app.box.com"], Free::Browser),
    ("pCloud", &["pcloud.com", "u.pcloud.link"], Free::Browser),
    ("Icedrive", &["icedrive.net"], Free::Browser),
    ("Terabox", &["terabox.com", "1024terabox.com", "teraboxapp.com"], Free::Browser),
    ("Sendspace", &["sendspace.com"], Free::Browser),
    ("Depositfiles", &["depositfiles.com", "dfiles.eu", "depositfiles.org", "dfiles.ru"], Free::Browser),
    ("Easybytez", &["easybytez.com", "easybytez.eu", "easybytez.me"], Free::Browser),
    (
        "Mixdrop",
        &["mixdrop.co", "mixdrop.ag", "mixdrop.to", "mixdrop.sx", "mixdrop.club", "mixdrop.cfd"],
        Free::Browser,
    ),
    (
        "Streamtape",
        &["streamtape.com", "streamtape.to", "watchadsontape.com", "adblockeronstreamtape.com"],
        Free::Browser,
    ),
    ("Doodstream", &["dood.la", "doodstream.com", "dood.wf"], Free::Browser),
    ("Filestore", &["filestore.to", "filestore.me"], Free::Browser),
    ("Uploadgig", &["uploadgig.com"], Free::Browser),
    ("Alfafile", &["alfafile.net"], Free::Browser),
    ("Ex-load", &["ex-load.com"], Free::Browser),
    ("Prefiles", &["prefiles.com"], Free::Browser),
    ("Darkibox", &["darkibox.com"], Free::Browser),
    // Free flow not written yet: handled by [`Free::Auto`].
    ("Filer.net", &["filer.net"], Free::Auto),
    ("Uloz.to", &["uloz.to", "ulozto.cz", "ulozto.net", "ulozto.sk"], Free::Auto),
    ("File.al", &["file.al"], Free::Auto),
    ("Rapidrar", &["rapidrar.com"], Free::Auto),
    ("Upstore", &["upstore.net"], Free::Auto),
    ("Filenext", &["filenext.com"], Free::Auto),
    ("Hotlink.cc", &["hotlink.cc"], Free::Auto),
    ("Uploadboy", &["uploadboy.com", "uploadboy.me"], Free::Auto),
    ("Rockfile", &["rockfile.co", "rockfile.eu"], Free::Auto),
    ("Takefile", &["takefile.link"], Free::Auto),
    ("Wipfiles", &["wipfiles.net"], Free::Auto),
    ("Xubster", &["xubster.com"], Free::Auto),
    ("Ubiqfile", &["ubiqfile.com"], Free::Auto),
    ("Daofile", &["daofile.com"], Free::Auto),
    ("Fireget", &["fireget.com"], Free::Auto),
    ("Wdupload", &["wdupload.com"], Free::Auto),
    ("Uploadbox", &["uploadbox.io"], Free::Auto),
    ("Solidfiles", &["solidfiles.com"], Free::Auto),
    ("Simfileshare", &["simfileshare.net"], Free::Auto),
    ("Gigapeta", &["gigapeta.com"], Free::Auto),
    ("4shared", &["4shared.com"], Free::Auto),
    ("Fshare", &["fshare.vn"], Free::Auto),
    ("Free.fr", &["dl.free.fr"], Free::Auto),
    ("Voe", &["voe.sx"], Free::Auto),
    ("Mp4upload", &["mp4upload.com"], Free::Auto),
    ("Upstream", &["upstream.to"], Free::Auto),
    ("Buzzheavier", &["buzzheavier.com"], Free::Auto),
    ("Qiwi", &["qiwi.gg"], Free::Auto),
    ("Vikingfile", &["vikingfile.com"], Free::Auto),
    ("1cloudfile", &["1cloudfile.com"], Free::Auto),
    ("Akirabox", &["akirabox.com", "akirabox.to"], Free::Auto),
];

fn entry_of(url: &Url) -> Option<&'static (&'static str, &'static [&'static str], Free)> {
    let host = url.host_str()?.to_ascii_lowercase();
    HOSTERS.iter().find(|(_, domains, _)| domains.iter().any(|d| host == *d || host.ends_with(&format!(".{d}"))))
}

/// Hoster name for a link, if it is a known file hoster.
pub fn hoster_of(url: &Url) -> Option<&'static str> {
    entry_of(url).map(|(name, _, _)| *name)
}

pub fn free_mode_of(url: &Url) -> Option<Free> {
    entry_of(url).map(|(_, _, free)| *free)
}

/// Resolves a known hoster link with the free mode only: no account, no
/// debrid service. Used by the resolver as its last route and by the weekly
/// live hoster checks (`crates/bd-core/tests/hosters_live.rs`).
///
/// Wait timers are honoured through `slot`. A captcha that only a browser
/// can pass comes back as [`FreeError::Captcha`]; code captchas go to `ask`
/// when given.
pub async fn resolve_free(
    url: &Url,
    slot: &Arc<ControlSlot>,
    reconnect: Option<&free::Reconnect>,
    ask: Option<&free::CaptchaAsk>,
) -> Result<Resolved, FreeError> {
    let Some((hoster, _, free_mode)) = entry_of(url).copied() else {
        return Err(FreeError::Other("not a known hoster link".into()));
    };
    if let Some(direct) = free_direct(url) {
        return Ok(Resolved { via: format!("{hoster} (free)"), ..Resolved::direct(direct) });
    }
    free_flow(url, hoster, free_mode, slot, reconnect, ask).await
}

/// The free flow of one hoster, picked from its [`Free`] mode.
async fn free_flow(
    url: &Url,
    hoster: &str,
    free_mode: Free,
    slot: &Arc<ControlSlot>,
    reconnect: Option<&free::Reconnect>,
    ask: Option<&free::CaptchaAsk>,
) -> Result<Resolved, FreeError> {
    match free_mode {
        Free::OneFichier => free::onefichier(url, slot, reconnect).await,
        Free::XFileSharing => free::xfilesharing(url, slot, &format!("{hoster} (free)"), ask).await,
        Free::MediaFire => free::mediafire(url).await,
        Free::Gofile => free::gofile(url).await,
        Free::GoogleDrive => free::google_drive(url).await,
        Free::Krakenfiles => free::krakenfiles(url).await,
        Free::FuckingFast => free::fuckingfast(url).await,
        Free::Pixeldrain | Free::Dropbox => Err(FreeError::Other("this link is not a file link".into())),
        Free::Auto => match free::sniff(url).await {
            free::Sniff::Xfs => free::xfilesharing(url, slot, &format!("{hoster} (free)"), ask).await,
            free::Sniff::File => Ok(Resolved { via: format!("{hoster} (free)"), ..Resolved::direct(url.clone()) }),
            free::Sniff::Page | free::Sniff::Unknown => Err(FreeError::Captcha(url.clone())),
        },
        Free::Browser => Err(FreeError::Captcha(url.clone())),
    }
}

/// Hosters whose links become direct without any page or account.
fn free_direct(url: &Url) -> Option<Url> {
    match free_mode_of(url)? {
        // https://pixeldrain.com/u/ID → https://pixeldrain.com/api/file/ID
        Free::Pixeldrain => {
            let mut segments = url.path_segments()?;
            match (segments.next(), segments.next()) {
                (Some("u"), Some(id)) if !id.is_empty() => {
                    Url::parse(&format!("https://pixeldrain.com/api/file/{id}?download")).ok()
                }
                (Some("api"), _) => Some(url.clone()),
                _ => None,
            }
        }
        // Dropbox shares become direct downloads with dl=1.
        Free::Dropbox => {
            let mut direct = url.clone();
            let pairs: Vec<(String, String)> =
                url.query_pairs().filter(|(k, _)| k != "dl").map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
            direct.query_pairs_mut().clear().extend_pairs(pairs).append_pair("dl", "1");
            Some(direct)
        }
        _ => None,
    }
}

/// Result of checking a hoster link for the link grabber, before anything is
/// downloaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkCheck {
    Online {
        name: Option<String>,
        size: Option<u64>,
    },
    Offline(String),
    /// The hoster cannot tell without a captcha, a browser or an account.
    /// The text says why; the link can still be downloaded.
    Unknown(String),
    /// The check itself failed (network, server error): worth checking again.
    Error(String),
}

/// Reasons shown for [`LinkCheck::Unknown`]. Kept as constants so the app can
/// translate them.
pub const UNKNOWN_CAPTCHA: &str = "The site shows the file only after a captcha or a browser check";
pub const UNKNOWN_NO_INFO: &str = "The page shows no file name or size";
pub const UNKNOWN_SESSION: &str = "This hoster needs a session to list files: checked when downloading";
pub const UNKNOWN_HOSTER: &str = "No check available for this hoster: checked when downloading";

/// Checks a hoster link without downloading it: the hoster's free API when
/// it has one, otherwise the file page read like a visitor.
///
/// This is the check hook of the hoster modules: a hoster with a cheaper or
/// more reliable way to check a link gets its own arm here (see
/// `docs/adding-a-hoster.md`). It never solves a captcha: when the site hides
/// the file behind one, the answer is [`LinkCheck::Unknown`].
pub async fn check_link(url: &Url) -> LinkCheck {
    let result = match free_mode_of(url) {
        Some(Free::OneFichier) => free::onefichier_check(url).await,
        Some(Free::Pixeldrain) => free::pixeldrain_check(url).await,
        Some(Free::Dropbox) => match free_direct(url) {
            Some(direct) => free::head_info(&direct).await,
            None => return LinkCheck::Unknown(UNKNOWN_HOSTER.to_owned()),
        },
        Some(Free::Gofile) => return LinkCheck::Unknown(UNKNOWN_SESSION.to_owned()),
        Some(_) => free::page_info(url).await,
        None => return LinkCheck::Unknown(UNKNOWN_HOSTER.to_owned()),
    };
    link_check_of(result)
}

fn link_check_of(result: Result<PageInfo, FreeError>) -> LinkCheck {
    match result {
        Ok(PageInfo { offline: true, .. }) => LinkCheck::Offline("file removed".to_owned()),
        Ok(PageInfo { name: None, size: None, .. }) => LinkCheck::Unknown(UNKNOWN_NO_INFO.to_owned()),
        Ok(PageInfo { name, size, .. }) => LinkCheck::Online { name, size },
        Err(FreeError::Offline(why)) => LinkCheck::Offline(why),
        Err(FreeError::Captcha(_)) => LinkCheck::Unknown(UNKNOWN_CAPTCHA.to_owned()),
        Err(FreeError::Other(why)) => LinkCheck::Error(why),
    }
}

/// Account details shown in the Accounts screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountCheck {
    pub premium: bool,
    pub summary: String,
}

/// What to do when a free download needs a captcha.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaptchaMode {
    #[default]
    Browser,
    Notify,
    Skip,
}

/// Called with the page, the hoster name and the mode when a captcha can only
/// be done in a browser.
pub type CaptchaHandler = Arc<dyn Fn(Url, String, CaptchaMode) + Send + Sync>;

#[derive(Clone)]
pub struct ResolverOptions {
    pub prefer_debrid: bool,
    pub free_fallback: bool,
    pub captcha: CaptchaMode,
    pub reconnect: Option<free::Reconnect>,
    /// How long the in-app captcha dialog waits for the user.
    pub captcha_timeout: std::time::Duration,
}

impl Default for ResolverOptions {
    fn default() -> Self {
        ResolverOptions {
            prefer_debrid: false,
            free_fallback: true,
            captcha: CaptchaMode::Browser,
            reconnect: None,
            captcha_timeout: std::time::Duration::from_secs(120),
        }
    }
}

/// Resolves links with the user's accounts and options.
pub struct HosterResolver {
    client: reqwest::Client,
    credentials: RwLock<Vec<(Account, String)>>,
    options: RwLock<ResolverOptions>,
    on_captcha: RwLock<Option<CaptchaHandler>>,
    ask_captcha: RwLock<Option<free::CaptchaFn>>,
    bridge: RwLock<Option<Arc<crate::bridge::Bridge>>>,
    tokens: Mutex<HashMap<String, String>>,
}

impl HosterResolver {
    pub fn new(client: reqwest::Client) -> Arc<Self> {
        Arc::new(HosterResolver {
            client,
            credentials: RwLock::default(),
            options: RwLock::default(),
            on_captcha: RwLock::default(),
            ask_captcha: RwLock::default(),
            bridge: RwLock::default(),
            tokens: Mutex::default(),
        })
    }

    pub fn set_credentials(&self, credentials: Vec<(Account, String)>) {
        *self.credentials.write().unwrap_or_else(|e| e.into_inner()) = credentials;
    }

    pub fn set_options(&self, options: ResolverOptions) {
        *self.options.write().unwrap_or_else(|e| e.into_inner()) = options;
    }

    /// Called with the page URL and the hoster name when a captcha is needed.
    pub fn set_captcha_handler(&self, handler: CaptchaHandler) {
        *self.on_captcha.write().unwrap_or_else(|e| e.into_inner()) = Some(handler);
    }

    /// The browser extension bridge: with a paired extension, a task whose
    /// hoster page was opened in the browser waits for the download the user
    /// starts there instead of failing.
    pub fn set_bridge(&self, bridge: Arc<crate::bridge::Bridge>) {
        *self.bridge.write().unwrap_or_else(|e| e.into_inner()) = Some(bridge);
    }

    /// Shows code and image captchas to the user inside the app.
    pub fn set_captcha_ask(&self, ask: free::CaptchaFn) {
        *self.ask_captcha.write().unwrap_or_else(|e| e.into_inner()) = Some(ask);
    }

    fn captcha_ask(&self, options: &ResolverOptions) -> Option<free::CaptchaAsk> {
        if options.captcha == CaptchaMode::Skip {
            return None;
        }
        let ask = self.ask_captcha.read().unwrap_or_else(|e| e.into_inner()).clone()?;
        Some(free::CaptchaAsk { ask, timeout: options.captcha_timeout })
    }

    fn account_for(&self, service_id: &str) -> Option<(Account, String)> {
        // Hosters and debrid services are part of the app: an enabled account
        // is all it takes.
        service(service_id)?;
        self.credentials
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|(a, _)| a.service == service_id)
            .cloned()
    }

    async fn resolve_inner(&self, url: &Url, slot: Arc<ControlSlot>) -> Result<Resolved, String> {
        let Some((hoster, _, free_mode)) = entry_of(url).copied() else {
            // Unknown site: a file, or an unknown XFileSharing hoster page?
            return match free::sniff(url).await {
                free::Sniff::Xfs => {
                    let name = url.host_str().unwrap_or("hoster").to_owned();
                    let options = self.options.read().unwrap_or_else(|e| e.into_inner()).clone();
                    let ask = self.captcha_ask(&options);
                    free::xfilesharing(url, &slot, &format!("{name} (free)"), ask.as_ref())
                        .await
                        .map_err(|e| format!("{name}: {e}"))
                }
                // A hoster missing from `HOSTERS`: debrid services know far
                // more hosters than this table, so let them try it.
                free::Sniff::Page => match self.try_debrid(url, &slot).await {
                    Ok(Some(resolved)) => Ok(resolved),
                    Ok(None) => Err("this link is a web page, not a file".to_owned()),
                    Err(e) => Err(e),
                },
                _ => Ok(Resolved::direct(url.clone())),
            };
        };
        let options = self.options.read().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(direct) = free_direct(url) {
            return Ok(Resolved { via: format!("{hoster} (free)"), ..Resolved::direct(direct) });
        }

        let mut errors: Vec<String> = Vec::new();
        if options.prefer_debrid {
            match self.try_debrid(url, &slot).await {
                Ok(Some(resolved)) => return Ok(resolved),
                Ok(None) => {}
                Err(e) => errors.push(e),
            }
        }
        match self.try_premium(hoster, free_mode, url, &slot).await {
            Ok(Some(resolved)) => return Ok(resolved),
            Ok(None) => {}
            Err(e) => errors.push(e),
        }
        if !options.prefer_debrid {
            match self.try_debrid(url, &slot).await {
                Ok(Some(resolved)) => return Ok(resolved),
                Ok(None) => {}
                Err(e) => errors.push(e),
            }
        }

        if options.free_fallback {
            slot.set_status(Some("Free mode…"));
            let ask = self.captcha_ask(&options);
            let result = free_flow(url, hoster, free_mode, &slot, options.reconnect.as_ref(), ask.as_ref()).await;
            slot.set_status(None);
            match result {
                Ok(resolved) => return Ok(resolved),
                Err(FreeError::Captcha(page)) => {
                    let message = match options.captcha {
                        CaptchaMode::Browser => {
                            format!("{hoster} free mode needs a check in your browser: the page was opened there")
                        }
                        CaptchaMode::Notify => {
                            format!("{hoster} free mode needs a check in your browser: open the link there")
                        }
                        CaptchaMode::Skip => format!("{hoster} free mode needs a check in a browser: skipped"),
                    };
                    if options.captcha != CaptchaMode::Skip {
                        if let Some(handler) = self.on_captcha.read().unwrap_or_else(|e| e.into_inner()).clone() {
                            handler(page.clone(), hoster.to_owned(), options.captcha);
                        }
                    }
                    if let Some(resolved) = self.wait_for_browser(&page, hoster, &options, &slot).await {
                        return Ok(resolved);
                    }
                    errors.push(message);
                }
                Err(e) => errors.push(format!("{hoster}: {e}")),
            }
        }

        Err(errors.pop().unwrap_or_else(|| format!("{hoster}: add a premium or debrid account, or turn on free mode")))
    }

    /// With a paired browser extension, waits for the download the user starts
    /// on the hoster page after passing the check there. The user does the
    /// check; this only picks up the link of the download they started.
    async fn wait_for_browser(
        &self,
        page: &Url,
        hoster: &str,
        options: &ResolverOptions,
        slot: &Arc<ControlSlot>,
    ) -> Option<Resolved> {
        if options.captcha != CaptchaMode::Browser {
            return None;
        }
        let bridge = self.bridge.read().unwrap_or_else(|e| e.into_inner()).clone().filter(|b| b.is_active())?;
        slot.set_status(Some(crate::bridge::WAITING_STATUS));
        let download =
            bridge.wait_for_download(page, hoster, crate::bridge::BROWSER_WAIT, || slot.is_cancelled()).await;
        slot.set_status(None);
        download?.into_resolved(hoster)
    }

    async fn try_premium(
        &self,
        hoster: &str,
        free_mode: Free,
        url: &Url,
        slot: &Arc<ControlSlot>,
    ) -> Result<Option<Resolved>, String> {
        match hoster {
            "1fichier" => match self.account_for("1fichier") {
                Some((_, key)) => self.onefichier(url, &key).await.map(Some),
                None => Ok(None),
            },
            "Rapidgator" => match self.account_for("rapidgator") {
                Some((account, password)) => self.rapidgator(url, &account.username, &password).await.map(Some),
                None => Ok(None),
            },
            "Keep2Share" | "Tezfiles" | "Fileboom" => match self.account_for(&hoster.to_ascii_lowercase()) {
                Some((account, password)) => self.keep2share(hoster, url, &account.username, &password).await.map(Some),
                None => Ok(None),
            },
            _ if free_mode == Free::XFileSharing => {
                let Some((account, password)) = premium_service_of(hoster).and_then(|s| self.account_for(s.id)) else {
                    return Ok(None);
                };
                slot.set_status(Some(&format!("{hoster}…")));
                let result = self.xfs_premium(hoster, url, &account.username, &password, slot).await;
                slot.set_status(None);
                result.map(Some)
            }
            _ => Ok(None),
        }
    }

    async fn try_debrid(&self, url: &Url, slot: &Arc<ControlSlot>) -> Result<Option<Resolved>, String> {
        let mut last = None;
        for svc in SERVICES.iter().filter(|s| s.kind == ServiceKind::Debrid) {
            let Some((account, secret)) = self.account_for(svc.id) else { continue };
            slot.set_status(Some(&format!("{}…", svc.name)));
            let result = match svc.id {
                "real-debrid" => self.real_debrid(url, &secret).await,
                "alldebrid" => self.alldebrid(url, &secret).await,
                "premiumize" => self.premiumize(url, &secret).await,
                "debrid-link" => self.debrid_link(url, &secret).await,
                "torbox" => self.torbox(url, &secret, slot).await,
                "offcloud" => self.offcloud(url, &secret).await,
                "linksnappy" => self.linksnappy(url, &account.username, &secret).await,
                "mega-debrid" => self.mega_debrid(url, &account.username, &secret).await,
                _ => continue,
            };
            slot.set_status(None);
            match result {
                Ok(resolved) => return Ok(Some(resolved)),
                Err(e) => {
                    tracing::info!(service = svc.id, error = %e, "debrid could not unlock the link");
                    last = Some(format!("{}: {e}", svc.name));
                }
            }
        }
        last.map_or(Ok(None), Err)
    }

    async fn json(&self, request: reqwest::RequestBuilder) -> Result<Value, String> {
        let response = request.send().await.map_err(|e| e.to_string())?;
        let status = response.status();
        response.json().await.map_err(|e| format!("invalid answer ({status}): {e}"))
    }

    fn resolved(link: &str, name: Option<&str>, via: &str) -> Result<Resolved, String> {
        Ok(Resolved {
            url: Url::parse(link).map_err(|e| e.to_string())?,
            headers: Vec::new(),
            file_name: name.map(str::to_owned),
            via: via.to_owned(),
        })
    }

    async fn real_debrid(&self, url: &Url, token: &str) -> Result<Resolved, String> {
        let body = self
            .json(
                self.client
                    .post("https://api.real-debrid.com/rest/1.0/unrestrict/link")
                    .bearer_auth(token)
                    .form(&[("link", url.as_str())]),
            )
            .await?;
        let link = body["download"].as_str().ok_or_else(|| api_error(&body, "error"))?;
        Self::resolved(link, body["filename"].as_str(), "Real-Debrid")
    }

    async fn alldebrid(&self, url: &Url, key: &str) -> Result<Resolved, String> {
        let body = self
            .json(self.client.get("https://api.alldebrid.com/v4/link/unlock").query(&[
                ("agent", AGENT),
                ("apikey", key),
                ("link", url.as_str()),
            ]))
            .await?;
        if body["status"] != "success" {
            return Err(api_error(&body["error"], "message"));
        }
        let link =
            body["data"]["link"].as_str().filter(|l| !l.is_empty()).ok_or("AllDebrid is still preparing this link")?;
        Self::resolved(link, body["data"]["filename"].as_str(), "AllDebrid")
    }

    async fn premiumize(&self, url: &Url, key: &str) -> Result<Resolved, String> {
        let body = self
            .json(
                self.client
                    .post("https://www.premiumize.me/api/transfer/directdl")
                    .query(&[("apikey", key)])
                    .form(&[("src", url.as_str())]),
            )
            .await?;
        if body["status"] != "success" {
            return Err(api_error(&body, "message"));
        }
        let first = &body["content"][0];
        let link = first["link"].as_str().ok_or("Premiumize returned no file")?;
        Self::resolved(link, first["path"].as_str().and_then(|p| p.rsplit('/').next()), "Premiumize")
    }

    /// https://debrid-link.com/api_doc/v2
    async fn debrid_link(&self, url: &Url, token: &str) -> Result<Resolved, String> {
        let body = self
            .json(
                self.client
                    .post("https://debrid-link.com/api/v2/downloader/add")
                    .bearer_auth(token)
                    .json(&serde_json::json!({ "url": url.as_str() })),
            )
            .await?;
        if body["success"] != true {
            return Err(api_error(&body, "error"));
        }
        let link = body["value"]["downloadUrl"].as_str().ok_or("Debrid-Link returned no link")?;
        Self::resolved(link, body["value"]["name"].as_str(), "Debrid-Link")
    }

    /// https://api-docs.torbox.app: the file is first fetched by TorBox.
    async fn torbox(&self, url: &Url, token: &str, slot: &Arc<ControlSlot>) -> Result<Resolved, String> {
        let created = self
            .json(
                self.client
                    .post("https://api.torbox.app/v1/api/webdl/createwebdownload")
                    .bearer_auth(token)
                    .form(&[("link", url.as_str())]),
            )
            .await?;
        if created["success"] != true {
            return Err(api_error(&created, "detail"));
        }
        let id = created["data"]["webdownload_id"].as_u64().ok_or("TorBox returned no id")?;
        for _ in 0..120 {
            if slot.is_cancelled() {
                return Err("cancelled".into());
            }
            let link = self
                .json(self.client.get("https://api.torbox.app/v1/api/webdl/requestdl").query(&[
                    ("token", token.to_owned()),
                    ("web_id", id.to_string()),
                    ("zip_link", "false".to_owned()),
                ]))
                .await?;
            if let Some(direct) = link["data"].as_str().filter(|l| l.starts_with("http")) {
                return Self::resolved(direct, None, "TorBox");
            }
            slot.set_status(Some("TorBox is preparing the file…"));
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        Err("TorBox did not finish preparing the file".into())
    }

    /// https://offcloud.com/api
    async fn offcloud(&self, url: &Url, key: &str) -> Result<Resolved, String> {
        let body = self
            .json(
                self.client
                    .post("https://offcloud.com/api/instant/download")
                    .query(&[("key", key)])
                    .form(&[("url", url.as_str())]),
            )
            .await?;
        let link = body["url"].as_str().ok_or_else(|| api_error(&body, "error"))?;
        Self::resolved(link, body["fileName"].as_str(), "Offcloud")
    }

    /// https://linksnappy.com/api
    async fn linksnappy(&self, url: &Url, user: &str, password: &str) -> Result<Resolved, String> {
        let client = free::session_client();
        let login: Value = client
            .get("https://linksnappy.com/api/AUTHENTICATE")
            .query(&[("username", user), ("password", password)])
            .send()
            .await
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        if login["status"] != "OK" {
            return Err(api_error(&login, "error"));
        }
        let request = serde_json::json!({ "link": url.as_str() }).to_string();
        let body: Value = client
            .get("https://linksnappy.com/api/linkgen")
            .query(&[("genLinks", request.as_str())])
            .send()
            .await
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        let item = &body["links"][0];
        if item["status"] != "OK" {
            return Err(api_error(item, "error"));
        }
        let link = item["generated"].as_str().ok_or("LinkSnappy returned no link")?;
        Self::resolved(link, item["filename"].as_str(), "LinkSnappy")
    }

    /// https://www.mega-debrid.eu/index.php?page=api
    async fn mega_debrid(&self, url: &Url, user: &str, password: &str) -> Result<Resolved, String> {
        let token = self.mega_debrid_token(user, password).await?;
        let body = self
            .json(
                self.client
                    .post("https://www.mega-debrid.eu/api.php")
                    .query(&[("action", "getLink"), ("token", token.as_str())])
                    .form(&[("link", url.as_str())]),
            )
            .await?;
        if body["response_code"] != "ok" {
            self.tokens.lock().unwrap_or_else(|e| e.into_inner()).remove(&format!("mega-debrid:{user}"));
            return Err(api_error(&body, "response_text"));
        }
        let link = body["debridLink"].as_str().ok_or("Mega-Debrid returned no link")?.trim_matches('"');
        Self::resolved(link, None, "Mega-Debrid")
    }

    async fn mega_debrid_token(&self, user: &str, password: &str) -> Result<String, String> {
        let key = format!("mega-debrid:{user}");
        if let Some(token) = self.tokens.lock().unwrap_or_else(|e| e.into_inner()).get(&key).cloned() {
            return Ok(token);
        }
        let body = self
            .json(self.client.get("https://www.mega-debrid.eu/api.php").query(&[
                ("action", "connectUser"),
                ("login", user),
                ("password", password),
            ]))
            .await?;
        let token = body["token"].as_str().ok_or_else(|| api_error(&body, "response_text"))?.to_owned();
        self.tokens.lock().unwrap_or_else(|e| e.into_inner()).insert(key, token.clone());
        Ok(token)
    }

    /// Official API: https://api.1fichier.com/
    async fn onefichier(&self, url: &Url, key: &str) -> Result<Resolved, String> {
        let body = self
            .json(
                self.client
                    .post("https://api.1fichier.com/v1/download/get_token.cgi")
                    .bearer_auth(key)
                    .json(&serde_json::json!({ "url": url.as_str() })),
            )
            .await?;
        if body["status"] != "OK" {
            return Err(api_error(&body, "message"));
        }
        let link = body["url"].as_str().ok_or("1fichier returned no link")?;
        Self::resolved(link, None, "1fichier premium")
    }

    /// Official API v2: https://rapidgator.net/article/api/
    async fn rapidgator(&self, url: &Url, login: &str, password: &str) -> Result<Resolved, String> {
        let file_id = url
            .path_segments()
            .and_then(|mut s| {
                let first = s.next()?;
                if first == "file" {
                    s.next()
                } else {
                    Some(first)
                }
            })
            .filter(|id| !id.is_empty())
            .ok_or("this is not a Rapidgator file link")?
            .to_owned();
        let key = format!("rapidgator:{login}");
        let cached = self.tokens.lock().unwrap_or_else(|e| e.into_inner()).get(&key).cloned();
        let token = match cached {
            Some(token) => token,
            None => {
                let body = self
                    .json(
                        self.client
                            .get("https://rapidgator.net/api/v2/user/login")
                            .query(&[("login", login), ("password", password)]),
                    )
                    .await?;
                let token = body["response"]["token"].as_str().ok_or_else(|| api_error(&body, "details"))?.to_owned();
                self.tokens.lock().unwrap_or_else(|e| e.into_inner()).insert(key.clone(), token.clone());
                token
            }
        };
        let body = self
            .json(
                self.client
                    .get("https://rapidgator.net/api/v2/file/download")
                    .query(&[("file_id", file_id.as_str()), ("token", token.as_str())]),
            )
            .await?;
        let Some(link) = body["response"]["download_url"].as_str() else {
            // The session may have expired: log in again next time.
            self.tokens.lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
            return Err(api_error(&body, "details"));
        };
        Self::resolved(link, None, "Rapidgator premium")
    }

    /// Keep2Share, Tezfiles and Fileboom share one official API:
    /// <https://keep2share.github.io/api/>
    async fn keep2share(&self, hoster: &str, url: &Url, login: &str, password: &str) -> Result<Resolved, String> {
        let file_id = k2s_file_id(url).ok_or_else(|| format!("this is not a {hoster} file link"))?;
        let api = k2s_api(hoster);
        let key = format!("{}:{login}", hoster.to_ascii_lowercase());
        let token = self.keep2share_token(hoster, login, password).await?;
        let body = self
            .json(
                self.client
                    .post(format!("{api}/getUrl"))
                    .json(&serde_json::json!({ "auth_token": token, "file_id": file_id })),
            )
            .await?;
        let Some(link) = body["url"].as_str().filter(|_| body["status"] == "success") else {
            // The session may have expired: log in again next time.
            self.tokens.lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
            return Err(api_error(&body, "message"));
        };
        Self::resolved(link, None, &format!("{hoster} premium"))
    }

    async fn keep2share_token(&self, hoster: &str, login: &str, password: &str) -> Result<String, String> {
        let key = format!("{}:{login}", hoster.to_ascii_lowercase());
        if let Some(token) = self.tokens.lock().unwrap_or_else(|e| e.into_inner()).get(&key).cloned() {
            return Ok(token);
        }
        let body = self
            .json(
                self.client
                    .post(format!("{}/login", k2s_api(hoster)))
                    .json(&serde_json::json!({ "username": login, "password": password })),
            )
            .await?;
        if body["errorCode"] == 33 {
            return Err(format!("{hoster} asks for a captcha to log in: log in once on the site, then try again"));
        }
        let token = body["auth_token"].as_str().ok_or_else(|| api_error(&body, "message"))?.to_owned();
        self.tokens.lock().unwrap_or_else(|e| e.into_inner()).insert(key, token.clone());
        Ok(token)
    }

    /// XFileSharing sites have no common premium API: log in through the
    /// site's form with the user's own account, then follow the download
    /// page in that session, which a premium account gets without waits or
    /// captchas.
    async fn xfs_premium(
        &self,
        hoster: &str,
        url: &Url,
        login: &str,
        password: &str,
        slot: &Arc<ControlSlot>,
    ) -> Result<Resolved, String> {
        let site = Url::parse(&format!("{}://{}/", url.scheme(), url.host_str().unwrap_or_default()))
            .map_err(|e| e.to_string())?;
        let via = format!("{hoster} premium");
        let session = free::xfs_login(&site, login, password).await.map_err(|e| format!("{hoster}: {e}"))?;
        // No captcha dialog here: a premium download that still asks for
        // one falls back to the next route.
        free::xfilesharing_with(&session, url, slot, &via, None).await.map_err(|e| format!("{hoster}: {e}"))
    }

    /// Link grabber check: the hoster's own check first; when it cannot tell,
    /// the link-check API of a configured debrid service.
    pub async fn check_link(&self, url: &Url) -> LinkCheck {
        let first = check_link(url).await;
        if matches!(first, LinkCheck::Online { .. } | LinkCheck::Offline(_)) {
            return first;
        }
        for svc in SERVICES.iter().filter(|s| s.kind == ServiceKind::Debrid) {
            let Some((_, secret)) = self.account_for(svc.id) else { continue };
            let check = match svc.id {
                "real-debrid" => self.real_debrid_check(url, &secret).await,
                "alldebrid" => self.alldebrid_check(url, &secret).await,
                _ => continue,
            };
            match check {
                Ok(Some(found)) => return found,
                Ok(None) => {}
                Err(e) => tracing::debug!(service = svc.id, error = %e, "debrid link check failed"),
            }
        }
        first
    }

    /// <https://api.real-debrid.com/#post-unrestrict-check>
    async fn real_debrid_check(&self, url: &Url, token: &str) -> Result<Option<LinkCheck>, String> {
        let body = self
            .json(
                self.client
                    .post("https://api.real-debrid.com/rest/1.0/unrestrict/check")
                    .bearer_auth(token)
                    .form(&[("link", url.as_str())]),
            )
            .await?;
        Ok(real_debrid_check_of(&body))
    }

    /// <https://docs.alldebrid.com/#link-infos>
    async fn alldebrid_check(&self, url: &Url, key: &str) -> Result<Option<LinkCheck>, String> {
        let body = self
            .json(self.client.get("https://api.alldebrid.com/v4/link/infos").query(&[
                ("agent", AGENT),
                ("apikey", key),
                ("link[]", url.as_str()),
            ]))
            .await?;
        Ok(alldebrid_check_of(&body))
    }

    /// Validates an account and returns a short summary.
    pub async fn check_account(&self, service_id: &str, username: &str, secret: &str) -> Result<AccountCheck, String> {
        let checked_later =
            || Ok(AccountCheck { premium: true, summary: "Saved, checked on first download".to_owned() });
        match service_id {
            "real-debrid" => {
                let body =
                    self.json(self.client.get("https://api.real-debrid.com/rest/1.0/user").bearer_auth(secret)).await?;
                let kind = body["type"].as_str().ok_or_else(|| api_error(&body, "error"))?;
                let premium = kind == "premium";
                let until = body["expiration"].as_str().map(|d| d.get(..10).unwrap_or(d).to_owned());
                Ok(AccountCheck { premium, summary: summary(body["username"].as_str(), premium, until) })
            }
            "alldebrid" => {
                let body = self
                    .json(
                        self.client
                            .get("https://api.alldebrid.com/v4/user")
                            .query(&[("agent", AGENT), ("apikey", secret)]),
                    )
                    .await?;
                if body["status"] != "success" {
                    return Err(api_error(&body["error"], "message"));
                }
                let user = &body["data"]["user"];
                let premium = user["isPremium"].as_bool().unwrap_or(false);
                Ok(AccountCheck { premium, summary: summary(user["username"].as_str(), premium, None) })
            }
            "premiumize" => {
                let body = self
                    .json(self.client.get("https://www.premiumize.me/api/account/info").query(&[("apikey", secret)]))
                    .await?;
                if body["status"] != "success" {
                    return Err(api_error(&body, "message"));
                }
                let premium = body["premium_until"].as_u64().is_some_and(|t| t > 0);
                Ok(AccountCheck { premium, summary: summary(None, premium, None) })
            }
            "debrid-link" => {
                let body = self
                    .json(self.client.get("https://debrid-link.com/api/v2/account/infos").bearer_auth(secret))
                    .await?;
                if body["success"] != true {
                    return Err(api_error(&body, "error"));
                }
                let premium = body["value"]["accountType"].as_i64().is_some_and(|t| t > 0);
                Ok(AccountCheck { premium, summary: summary(body["value"]["pseudo"].as_str(), premium, None) })
            }
            "torbox" => {
                let body =
                    self.json(self.client.get("https://api.torbox.app/v1/api/user/me").bearer_auth(secret)).await?;
                if body["success"] != true {
                    return Err(api_error(&body, "detail"));
                }
                let premium = body["data"]["plan"].as_i64().is_some_and(|p| p > 0);
                Ok(AccountCheck { premium, summary: summary(body["data"]["email"].as_str(), premium, None) })
            }
            "mega-debrid" => {
                self.tokens.lock().unwrap_or_else(|e| e.into_inner()).remove(&format!("mega-debrid:{username}"));
                self.mega_debrid_token(username, secret).await?;
                Ok(AccountCheck { premium: true, summary: summary(Some(username), true, None) })
            }
            "linksnappy" => {
                let body = self
                    .json(
                        self.client
                            .get("https://linksnappy.com/api/AUTHENTICATE")
                            .query(&[("username", username), ("password", secret)]),
                    )
                    .await?;
                if body["status"] != "OK" {
                    return Err(api_error(&body, "error"));
                }
                Ok(AccountCheck { premium: true, summary: summary(Some(username), true, None) })
            }
            "rapidgator" => {
                let body = self
                    .json(
                        self.client
                            .get("https://rapidgator.net/api/v2/user/login")
                            .query(&[("login", username), ("password", secret)]),
                    )
                    .await?;
                let user = &body["response"]["user"];
                if user.is_null() {
                    return Err(api_error(&body, "details"));
                }
                let premium = user["is_premium"].as_bool().unwrap_or(false);
                Ok(AccountCheck { premium, summary: summary(Some(username), premium, None) })
            }
            "keep2share" | "tezfiles" | "fileboom" => {
                let hoster = service(service_id).map_or("Keep2Share", |s| s.name);
                self.tokens.lock().unwrap_or_else(|e| e.into_inner()).remove(&format!("{service_id}:{username}"));
                let token = self.keep2share_token(hoster, username, secret).await?;
                let body = self
                    .json(
                        self.client
                            .post(format!("{}/accountInfo", k2s_api(hoster)))
                            .json(&serde_json::json!({ "auth_token": token })),
                    )
                    .await?;
                if body["status"] != "success" {
                    return Err(api_error(&body, "message"));
                }
                let until = body["account_expires"].as_str().map(|d| d.get(..10).unwrap_or(d).to_owned());
                let premium = until.is_some();
                Ok(AccountCheck { premium, summary: summary(Some(username), premium, until) })
            }
            "1fichier" | "offcloud" => checked_later(),
            id if service(id)
                .is_some_and(|s| s.kind == ServiceKind::Premium && premium_service_of(s.name).is_some()) =>
            {
                // XFileSharing site: the login is checked, the premium status
                // is seen on the first download.
                let name = service(id).map_or(id, |s| s.name);
                let domain = HOSTERS.iter().find(|(n, _, _)| *n == name).map(|(_, d, _)| d[0]).unwrap_or_default();
                let site = Url::parse(&format!("https://{domain}/")).map_err(|e| e.to_string())?;
                free::xfs_login(&site, username, secret).await.map_err(|e| e.to_string())?;
                checked_later()
            }
            other => Err(format!("unknown service `{other}`")),
        }
    }
}

/// The premium account service of an XFileSharing hoster, matched by name.
fn premium_service_of(hoster: &str) -> Option<&'static crate::accounts::Service> {
    let xfs = HOSTERS.iter().any(|(name, _, free)| *name == hoster && *free == Free::XFileSharing);
    SERVICES.iter().find(|s| xfs && s.kind == ServiceKind::Premium && s.name == hoster)
}

/// API base of the Keep2Share family.
fn k2s_api(hoster: &str) -> &'static str {
    match hoster {
        "Tezfiles" => "https://tezfiles.com/api/v2",
        "Fileboom" => "https://fboom.me/api/v2",
        _ => "https://keep2share.cc/api/v2",
    }
}

/// `https://k2s.cc/file/<id>/name.rar` → `<id>`.
fn k2s_file_id(url: &Url) -> Option<String> {
    let mut segments = url.path_segments()?;
    while let Some(segment) = segments.next() {
        if segment == "file" {
            return segments.next().filter(|id| !id.is_empty()).map(str::to_owned);
        }
    }
    None
}

fn summary(user: Option<&str>, premium: bool, until: Option<String>) -> String {
    let mut s = if premium { "Premium".to_owned() } else { "Free account".to_owned() };
    if let Some(until) = until {
        s.push_str(&format!(" until {until}"));
    }
    if let Some(user) = user {
        s.push_str(&format!(" · {user}"));
    }
    s
}

/// Real-Debrid check answer: `filename`/`filesize`, or an error code.
fn real_debrid_check_of(body: &Value) -> Option<LinkCheck> {
    if let Some(name) = body["filename"].as_str().filter(|n| !n.is_empty()) {
        return Some(LinkCheck::Online { name: Some(name.to_owned()), size: body["filesize"].as_u64() });
    }
    let error = body["error"].as_str().unwrap_or_default();
    (error.contains("unavailable_file") || error.contains("file_unavailable"))
        .then(|| LinkCheck::Offline("file removed".to_owned()))
}

/// AllDebrid `link/infos` answer: one entry per link, with `error` when down.
fn alldebrid_check_of(body: &Value) -> Option<LinkCheck> {
    if body["status"] != "success" {
        return None;
    }
    let info = &body["data"]["infos"][0];
    if info["error"]["code"] == "LINK_DOWN" {
        return Some(LinkCheck::Offline("file removed".to_owned()));
    }
    let name = info["filename"].as_str().filter(|n| !n.is_empty())?;
    Some(LinkCheck::Online { name: Some(name.to_owned()), size: info["size"].as_u64() })
}

fn api_error(value: &Value, field: &str) -> String {
    value[field]
        .as_str()
        .or_else(|| value["error"].as_str())
        .or_else(|| value["message"].as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("unexpected answer: {value}"))
}

impl LinkResolver for HosterResolver {
    fn resolve<'a>(&'a self, url: &'a Url, slot: Arc<ControlSlot>) -> BoxFuture<'a, Result<Resolved, String>> {
        Box::pin(self.resolve_inner(url, slot))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn recognises_hosters_and_aliases() {
        assert_eq!(hoster_of(&url("https://1fichier.com/?abc")), Some("1fichier"));
        assert_eq!(hoster_of(&url("https://www.dl4free.com/?abc")), Some("1fichier"));
        assert_eq!(hoster_of(&url("https://rg.to/file/123")), Some("Rapidgator"));
        assert_eq!(hoster_of(&url("https://uploady.to/abc/file.zip")), Some("Uploady"));
        assert_eq!(hoster_of(&url("https://dailyuploads.net/abc")), Some("Dailyuploads"));
        assert_eq!(free_mode_of(&url("https://uploady.io/abc")), Some(Free::XFileSharing));
        assert_eq!(hoster_of(&url("https://clicknupload.cc/abc")), Some("Clicknupload"));
        assert_eq!(hoster_of(&url("https://tusfiles.com/abc")), Some("Send.cm"));
        assert_eq!(hoster_of(&url("https://www.turbobit.cloud/download/free/abc")), Some("Turbobit"));
        assert_eq!(free_mode_of(&url("https://uloz.to/file/abc/f-rar")), Some(Free::Auto));
        assert_eq!(hoster_of(&url("https://example.com/a.zip")), None);
    }

    #[test]
    fn every_premium_service_has_a_route() {
        for svc in SERVICES.iter().filter(|s| s.kind == ServiceKind::Premium) {
            let api = matches!(svc.name, "1fichier" | "Rapidgator" | "Keep2Share" | "Tezfiles" | "Fileboom");
            assert!(api || premium_service_of(svc.name).is_some(), "{} has no premium route", svc.name);
            assert!(HOSTERS.iter().any(|(n, _, _)| *n == svc.name), "{} is not in HOSTERS", svc.name);
        }
        assert_eq!(premium_service_of("DDownload").map(|s| s.id), Some("ddownload"));
        assert!(premium_service_of("Rapidgator").is_none());
    }

    #[test]
    fn keep2share_file_ids() {
        assert_eq!(k2s_file_id(&url("https://k2s.cc/file/a1b2c3/f.rar")).as_deref(), Some("a1b2c3"));
        assert_eq!(k2s_file_id(&url("https://fboom.me/file/x9")).as_deref(), Some("x9"));
        assert_eq!(k2s_file_id(&url("https://tezfiles.com/")), None);
        assert_eq!(k2s_api("Tezfiles"), "https://tezfiles.com/api/v2");
    }

    #[test]
    fn hoster_domains_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for (_, domains, _) in HOSTERS {
            for d in *domains {
                assert!(seen.insert(*d), "{d} listed twice");
            }
        }
    }

    #[test]
    fn free_direct_links() {
        assert_eq!(
            free_direct(&url("https://pixeldrain.com/u/AbC123")).unwrap().as_str(),
            "https://pixeldrain.com/api/file/AbC123?download"
        );
        assert_eq!(
            free_direct(&url("https://www.dropbox.com/s/x/file.zip?dl=0")).unwrap().as_str(),
            "https://www.dropbox.com/s/x/file.zip?dl=1"
        );
        assert_eq!(free_direct(&url("https://1fichier.com/?abc")), None);
    }

    #[test]
    fn link_checks_never_claim_online_behind_a_captcha() {
        assert_eq!(
            link_check_of(Err(FreeError::Captcha(url("https://a.example/x")))),
            LinkCheck::Unknown(UNKNOWN_CAPTCHA.to_owned())
        );
        assert_eq!(link_check_of(Ok(PageInfo::default())), LinkCheck::Unknown(UNKNOWN_NO_INFO.to_owned()));
        assert_eq!(
            link_check_of(Ok(PageInfo { offline: true, ..PageInfo::default() })),
            LinkCheck::Offline("file removed".to_owned())
        );
        assert_eq!(link_check_of(Err(FreeError::Other("HTTP 502".into()))), LinkCheck::Error("HTTP 502".into()));
        assert_eq!(
            link_check_of(Ok(PageInfo { name: Some("a.zip".into()), size: Some(3), offline: false })),
            LinkCheck::Online { name: Some("a.zip".into()), size: Some(3) }
        );
    }

    #[test]
    fn debrid_link_check_answers() {
        let rd = serde_json::json!({ "host": "x", "filename": "a.rar", "filesize": 42, "supported": 1 });
        assert_eq!(real_debrid_check_of(&rd), Some(LinkCheck::Online { name: Some("a.rar".into()), size: Some(42) }));
        let rd_down = serde_json::json!({ "error": "unavailable_file", "error_code": 24 });
        assert_eq!(real_debrid_check_of(&rd_down), Some(LinkCheck::Offline("file removed".into())));
        assert_eq!(real_debrid_check_of(&serde_json::json!({ "error": "hoster_unsupported" })), None);

        let ad = serde_json::json!({ "status": "success", "data": { "infos": [{ "filename": "b.zip", "size": 7 }] } });
        assert_eq!(alldebrid_check_of(&ad), Some(LinkCheck::Online { name: Some("b.zip".into()), size: Some(7) }));
        let ad_down =
            serde_json::json!({ "status": "success", "data": { "infos": [{ "error": { "code": "LINK_DOWN" } }] } });
        assert_eq!(alldebrid_check_of(&ad_down), Some(LinkCheck::Offline("file removed".into())));
    }

    #[tokio::test]
    async fn captcha_hosters_hand_the_page_to_the_user() {
        let resolver = HosterResolver::new(reqwest::Client::new());
        let opened = Arc::new(Mutex::new(Vec::new()));
        let sink = opened.clone();
        resolver.set_captcha_handler(Arc::new(move |page, hoster, _| sink.lock().unwrap().push((page, hoster))));
        let slot = Arc::new(ControlSlot::default());
        let err = resolver.resolve(&url("https://rapidgator.net/file/abc/f.rar.html"), slot).await.unwrap_err();
        assert!(err.contains("browser"), "{err}");
        assert_eq!(opened.lock().unwrap()[0].1, "Rapidgator");
    }
}
