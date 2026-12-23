mod database;
mod errors;
mod files;
mod logs;
#[cfg(target_os = "macos")]
mod macos_menu;
mod models;
mod platform;
mod routing;
mod ssh;
mod tunnel;

use database::{profiles, routing as routing_db, settings, sqlite::Database};
use eframe::egui::{self, Color32, RichText, Stroke, Vec2};
use logs::memory::LogBuffer;
use models::{
    connection::{ConnectionSnapshot, ConnectionStatus},
    routing::RoutingProfile,
    server::{AuthMethod, RoutingMode, ServerProfile, ServerProfileStatus},
};
use routing::manager::RoutingManager;
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        Arc,
    },
};
use tokio::{runtime::Runtime, sync::Mutex};
use tunnel::manager::TunnelManager;

static LIGHT_THEME: AtomicBool = AtomicBool::new(false);
static DARK_VARIANT: AtomicU8 = AtomicU8::new(0);
#[cfg(unix)]
static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn request_shutdown(_signal: libc::c_int) {
    SHUTDOWN_REQUESTED.store(true, Ordering::SeqCst);
}

#[cfg(unix)]
fn install_shutdown_signal_handlers() {
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = request_shutdown as *const () as libc::sighandler_t;
        action.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut action.sa_mask);
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::sigaction(signal, &action, std::ptr::null_mut());
        }
    }
}

/// The five dark surface palettes. Only low-saturation dark grays (surfaces,
/// borders, deep UI) are remapped; text and accents stay put so contrast is
/// preserved in every variant.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DarkVariant {
    Dark = 0,
    Charcoal = 1,
    Black = 2,
    DarkGrey = 3,
    Night = 4,
}

impl DarkVariant {
    fn from_u8(value: u8) -> Self {
        match value {
            1 => DarkVariant::Charcoal,
            2 => DarkVariant::Black,
            3 => DarkVariant::DarkGrey,
            4 => DarkVariant::Night,
            _ => DarkVariant::Dark,
        }
    }
    fn as_u8(self) -> u8 {
        self as u8
    }
}

/// The six selectable appearance themes (five dark variants plus light).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ThemeMode {
    Dark,
    Charcoal,
    Black,
    DarkGrey,
    Night,
    Light,
}

impl ThemeMode {
    pub(crate) const ALL: [ThemeMode; 6] = [
        ThemeMode::Dark,
        ThemeMode::Charcoal,
        ThemeMode::Black,
        ThemeMode::DarkGrey,
        ThemeMode::Night,
        ThemeMode::Light,
    ];
    pub(crate) fn label(self) -> &'static str {
        match self {
            ThemeMode::Dark => "Dark",
            ThemeMode::Charcoal => "Charcoal",
            ThemeMode::Black => "Black",
            ThemeMode::DarkGrey => "Dark Grey",
            ThemeMode::Night => "Night",
            ThemeMode::Light => "Light",
        }
    }
    pub(crate) fn as_setting(self) -> &'static str {
        match self {
            ThemeMode::Dark => "dark",
            ThemeMode::Charcoal => "charcoal",
            ThemeMode::Black => "black",
            ThemeMode::DarkGrey => "dark_grey",
            ThemeMode::Night => "night",
            ThemeMode::Light => "light",
        }
    }
    pub(crate) fn from_setting(value: &str) -> ThemeMode {
        match value {
            "charcoal" => ThemeMode::Charcoal,
            "black" => ThemeMode::Black,
            "dark_grey" => ThemeMode::DarkGrey,
            "night" => ThemeMode::Night,
            "light" => ThemeMode::Light,
            _ => ThemeMode::Dark,
        }
    }
    fn is_light(self) -> bool {
        self == ThemeMode::Light
    }
    fn dark_variant(self) -> DarkVariant {
        match self {
            ThemeMode::Charcoal => DarkVariant::Charcoal,
            ThemeMode::Black => DarkVariant::Black,
            ThemeMode::DarkGrey => DarkVariant::DarkGrey,
            ThemeMode::Night => DarkVariant::Night,
            _ => DarkVariant::Dark,
        }
    }
}

/// Reconstructs the active theme from the global light flag + dark variant.
fn current_theme() -> ThemeMode {
    if LIGHT_THEME.load(Ordering::Relaxed) {
        ThemeMode::Light
    } else {
        match DARK_VARIANT.load(Ordering::Relaxed) {
            1 => ThemeMode::Charcoal,
            2 => ThemeMode::Black,
            3 => ThemeMode::DarkGrey,
            4 => ThemeMode::Night,
            _ => ThemeMode::Dark,
        }
    }
}

fn apply_dark_variant(color: Color32, variant: DarkVariant) -> Color32 {
    if variant == DarkVariant::Dark {
        return color;
    }
    let (r, g, b) = (color.r(), color.g(), color.b());
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    // Saturated accents (status colors, file glyphs) keep their identity.
    if max - min >= 46 {
        return color;
    }
    // Bright grays are text / muted labels — leave them readable everywhere.
    let luminance = (r as u32 * 30 + g as u32 * 59 + b as u32 * 11) / 100;
    if luminance >= 80 {
        return color;
    }
    let (scale, lift, tint, tint_amount) = match variant {
        DarkVariant::Black => (0.5, 0.0, (0, 0, 0), 0.0),
        DarkVariant::Charcoal => (1.0, 8.0, (48, 40, 32), 0.16),
        DarkVariant::DarkGrey => (1.0, 18.0, (42, 42, 44), 0.10),
        DarkVariant::Night => (1.0, 4.0, (18, 26, 52), 0.26),
        DarkVariant::Dark => (1.0, 0.0, (0, 0, 0), 0.0),
    };
    let channel = |value: u8, tint_channel: u8| -> u8 {
        let scaled = value as f32 * scale + lift;
        let tinted = scaled * (1.0 - tint_amount) + tint_channel as f32 * tint_amount;
        tinted.clamp(0.0, 255.0).round() as u8
    };
    Color32::from_rgb(channel(r, tint.0), channel(g, tint.1), channel(b, tint.2))
}

/// Map a dark-mode gray luminance onto the OpenCode light palette using
/// piecewise-linear interpolation through hand-placed anchors that reproduce
/// OpenCode's light tokens: bg-deep `#fafafa` (250), bg-surface `#fcfcfc`
/// (252, intentionally lifted *above* the background so raised surfaces stay
/// elevated), border `#e5e5e5` (229), fg-muted `#6f6f6f` (111) and fg
/// `#171717` (23). A plain `250 - luminance` inversion instead produced muddy
/// gray surfaces (21→229) and over-heavy borders (38→212); this ramp keeps the
/// light theme clean and on-brand.
fn light_gray_from_luminance(luminance: u8) -> u8 {
    const RAMP: &[(u16, u16)] = &[
        (0, 251),
        (8, 250),  // bg-deep   #080808 → #fafafa
        (21, 252), // surface   #151515 → #fcfcfc (lifted above bg)
        (30, 251), // panels stay raised
        (38, 229), // border    #262626 → #e5e5e5
        (47, 215), // hover     #2f2f2f
        (62, 188),
        (82, 152),
        (113, 124),
        (140, 115),
        (160, 111), // fg-muted  #a0a0a0 → #6f6f6f
        (176, 95),
        (201, 45),
        (220, 30),
        (237, 23), // fg        #ededed → #171717
        (255, 20),
    ];
    let l = luminance as u16;
    for window in RAMP.windows(2) {
        let (x0, y0) = window[0];
        let (x1, y1) = window[1];
        if l <= x1 {
            if l == x0 {
                return y0 as u8;
            }
            let t = (l - x0) as f32 / (x1 - x0) as f32;
            return (y0 as f32 + t * (y1 as f32 - y0 as f32)).round() as u8;
        }
    }
    RAMP.last().map(|point| point.1 as u8).unwrap_or(20)
}

fn app_color(red: u8, green: u8, blue: u8) -> Color32 {
    if LIGHT_THEME.load(Ordering::Relaxed) {
        // Map bright dark-mode accents to darker, high-contrast light-mode
        // variants. Only foreground colors (icons, dots, glyphs, text) use these;
        // the single saturated background fill (the CONNECTED badge) is handled
        // at its call site.
        let light_accent = match (red, green, blue) {
            // Greens — status, connect, local machine, success
            (78, 222, 163) | (91, 225, 171) | (89, 214, 163) | (0, 165, 114) => Some((4, 120, 87)),
            (90, 215, 160) => Some((13, 148, 105)),
            (135, 200, 160) => Some((45, 130, 90)),
            // Ambers / oranges — warning, loading, archive, folder
            (241, 190, 86) | (245, 177, 92) | (245, 190, 90) => Some((180, 83, 9)),
            (245, 158, 11) => Some((194, 110, 8)),
            (233, 178, 76) => Some((180, 122, 18)),
            (170, 150, 105) => Some((140, 118, 74)),
            // Reds — error, delete, PDF
            (255, 140, 131) | (235, 109, 119) | (255, 180, 171) => Some((220, 38, 38)),
            (240, 110, 100) => Some((197, 42, 36)),
            (238, 128, 118) => Some((200, 45, 40)),
            (248, 113, 113) => Some((214, 42, 38)),
            // Blues — code, remote machine
            (96, 165, 250) => Some((37, 99, 220)),
            (125, 175, 225) => Some((52, 112, 182)),
            // Teal — document
            (45, 212, 191) => Some((13, 148, 136)),
            // Purple — image
            (167, 139, 250) => Some((122, 92, 214)),
            _ => None,
        };
        if let Some((r, g, b)) = light_accent {
            return Color32::from_rgb(r, g, b);
        }
        let min = red.min(green).min(blue);
        let max = red.max(green).max(blue);
        if max - min < 46 {
            let luminance = ((red as u16 * 30 + green as u16 * 59 + blue as u16 * 11) / 100) as u8;
            let mapped = light_gray_from_luminance(luminance);
            return Color32::from_rgb(mapped, mapped, mapped);
        }
        return Color32::from_rgb(red, green, blue);
    }
    let variant = DarkVariant::from_u8(DARK_VARIANT.load(Ordering::Relaxed));
    apply_dark_variant(Color32::from_rgb(red, green, blue), variant)
}

/// Faded color for text-edit placeholder (hint) text so it reads as a
/// suggestion rather than a real value. Passed via `RichText` because egui's
/// default hint color is only a 50% blend of the text color and stays too
/// prominent.
fn placeholder_color() -> Color32 {
    if LIGHT_THEME.load(Ordering::Relaxed) {
        Color32::from_gray(150)
    } else {
        Color32::from_gray(108)
    }
}

#[derive(Clone)]
struct AppState {
    database: Database,
    tunnel_manager: Arc<Mutex<TunnelManager>>,
    routing_manager: Arc<Mutex<RoutingManager>>,
    logs: LogBuffer,
    minimize_to_tray: Arc<AtomicBool>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    Servers,
    Connection,
    Explorer,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "snake_case")]
enum TabPage {
    #[default]
    Connection,
    Explorer,
    Home,
    Servers,
    Settings,
}

impl From<Page> for TabPage {
    fn from(page: Page) -> Self {
        match page {
            Page::Home => TabPage::Home,
            Page::Servers => TabPage::Servers,
            Page::Connection => TabPage::Connection,
            Page::Explorer => TabPage::Explorer,
            Page::Settings => TabPage::Settings,
        }
    }
}

impl From<TabPage> for Page {
    fn from(page: TabPage) -> Self {
        match page {
            TabPage::Connection => Page::Connection,
            TabPage::Explorer => Page::Explorer,
            TabPage::Home => Page::Home,
            TabPage::Servers => Page::Servers,
            TabPage::Settings => Page::Settings,
        }
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct ConnectionTab {
    id: String,
    name: String,
    profile_id: Option<String>,
    #[serde(skip)]
    page: TabPage,
}

#[derive(Clone)]
struct IpLocation {
    country: String,
    latitude: f32,
    longitude: f32,
}

type OsmTileKey = (u8, u32, u32);

struct OsmTileEvent {
    key: OsmTileKey,
    image: Option<egui::ColorImage>,
}

struct FileExplorerUi {
    profile: ServerProfile,
    local_path: String,
    remote_path: String,
    local_entries: Vec<files::Entry>,
    remote_entries: Vec<files::Entry>,
    local_loaded_path: Option<String>,
    remote_loaded_path: Option<String>,
    local_selected: std::collections::BTreeSet<PathBuf>,
    remote_selected: std::collections::BTreeSet<PathBuf>,
    local_error: Option<String>,
    remote_error: Option<String>,
    pending_host_key: Option<files::PendingHostKey>,
    loading_local: bool,
    loading_remote: bool,
    transfers: Vec<TransferJob>,
    next_transfer_id: u64,
    dialog: Option<FileExplorerDialog>,
    split_ratio: f32,
    active_remote: bool,
    local_anchor: Option<PathBuf>,
    remote_anchor: Option<PathBuf>,
    local_sort: FileSort,
    remote_sort: FileSort,
    local_request: u64,
    remote_request: u64,
    transfers_expanded: bool,
    local_history: Vec<PathBuf>,
    local_history_pos: usize,
    remote_history: Vec<PathBuf>,
    remote_history_pos: usize,
    local_show_hidden: bool,
    remote_show_hidden: bool,
    local_filter: String,
    remote_filter: String,
    local_filter_open: bool,
    remote_filter_open: bool,
    local_edit_path: bool,
    remote_edit_path: bool,
    local_rename: Option<(PathBuf, String)>,
    remote_rename: Option<(PathBuf, String)>,
    vertical_split: bool,
    local_collapsed: bool,
    remote_collapsed: bool,
}

fn find_explorer_mut<'a>(
    active: &'a mut Option<FileExplorerUi>,
    background: &'a mut [FileExplorerUi],
    profile_id: &str,
) -> Option<&'a mut FileExplorerUi> {
    if active
        .as_ref()
        .is_some_and(|explorer| explorer.profile.id == profile_id)
    {
        active.as_mut()
    } else {
        background
            .iter_mut()
            .find(|explorer| explorer.profile.id == profile_id)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TransferJobState {
    Running,
    Done,
    Failed,
    Cancelled,
}

#[derive(Clone)]
struct TransferJob {
    id: u64,
    name: String,
    upload: bool,
    operation: bool,
    source: PathBuf,
    target: PathBuf,
    state: TransferJobState,
    started: std::time::Instant,
    progress: Option<Arc<files::TransferProgress>>,
    message: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FileSortColumn {
    Name,
    Size,
    Modified,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct ExplorerLayout {
    split_ratio: f32,
    vertical_split: bool,
    local_collapsed: bool,
    remote_collapsed: bool,
    local_show_hidden: bool,
    remote_show_hidden: bool,
}

fn push_path_history(history: &mut Vec<PathBuf>, pos: &mut usize, path: PathBuf) {
    history.truncate(*pos + 1);
    history.push(path);
    *pos = history.len() - 1;
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileSort {
    column: FileSortColumn,
    descending: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FileDialogKind {
    NewFolder,
    Move,
    Delete,
    Download,
}

struct FileExplorerDialog {
    kind: FileDialogKind,
    remote: bool,
    paths: Vec<PathBuf>,
    name: String,
    parent: PathBuf,
    destination: String,
    size: u64,
    error: Option<String>,
}

enum ExplorerEvent {
    Local(String, u64, PathBuf, Result<Vec<files::Entry>, String>),
    Remote(
        String,
        u64,
        Option<PathBuf>,
        Result<(String, Vec<files::Entry>), files::FileError>,
    ),
    Transfer(String, u64, Result<String, String>),
}

#[derive(Default)]
struct FilePaneActions {
    activated: bool,
    refresh: bool,
    new_folder: bool,
    move_items: bool,
    delete: bool,
    upload_selected: bool,
    download_selected: bool,
    download_request: Option<(PathBuf, u64)>,
    reveal_request: Option<PathBuf>,
    toggle_hidden: bool,
    toggle_orientation: bool,
    collapse: Option<bool>,
    rename_commit: Option<(PathBuf, PathBuf)>,
    drops: Vec<FileDrop>,
}

#[derive(Clone)]
struct FileDragPayload {
    remote: bool,
    path: PathBuf,
}

struct FileDrop {
    payload: FileDragPayload,
    target_remote: bool,
    target_dir: PathBuf,
}

struct NativeApp {
    runtime: Runtime,
    state: AppState,
    logo: egui::TextureHandle,
    page: Page,
    servers: Vec<ServerProfile>,
    selected: String,
    editing: Option<ServerProfile>,
    editing_port_text: Option<(String, String)>,
    routing: RoutingProfile,
    settings: std::collections::HashMap<String, String>,
    status: ConnectionSnapshot,
    original_ip: Option<String>,
    original_ip_loading: bool,
    query: String,
    message: Option<String>,
    endpoint: String,
    domain: String,
    diagnostic: Option<String>,
    reveal_ips: bool,
    delete_target: Option<ServerProfile>,
    confirm_clear_logs: bool,
    connection_events: std::sync::mpsc::Receiver<Result<ConnectionSnapshot, String>>,
    connection_sender: std::sync::mpsc::Sender<Result<ConnectionSnapshot, String>>,
    status_events: std::sync::mpsc::Receiver<ConnectionSnapshot>,
    original_ip_events: std::sync::mpsc::Receiver<Result<String, String>>,
    original_ip_sender: std::sync::mpsc::Sender<Result<String, String>>,
    geo_events: std::sync::mpsc::Receiver<(String, Option<IpLocation>, Option<IpLocation>)>,
    geo_sender: std::sync::mpsc::Sender<(String, Option<IpLocation>, Option<IpLocation>)>,
    geo_request_key: Option<String>,
    home_location: Option<IpLocation>,
    server_location: Option<IpLocation>,
    geo_loading: bool,
    osm_tiles: std::collections::HashMap<OsmTileKey, egui::TextureHandle>,
    pending_osm_tiles: std::collections::BTreeSet<OsmTileKey>,
    failed_osm_tiles: std::collections::HashMap<OsmTileKey, std::time::Instant>,
    osm_tile_events: std::sync::mpsc::Receiver<OsmTileEvent>,
    osm_tile_sender: std::sync::mpsc::Sender<OsmTileEvent>,
    osm_tile_slots: std::sync::Arc<tokio::sync::Semaphore>,
    osm_http_client: reqwest::Client,
    diagnostic_events: std::sync::mpsc::Receiver<String>,
    diagnostic_sender: std::sync::mpsc::Sender<String>,
    connection_busy: bool,
    explorer: Option<FileExplorerUi>,
    explorer_tabs: Vec<FileExplorerUi>,
    explorer_events: std::sync::mpsc::Receiver<ExplorerEvent>,
    explorer_sender: std::sync::mpsc::Sender<ExplorerEvent>,
    viewport_sized: bool,
    settings_section: usize,
    wizard_state: Option<(String, usize)>,
    about_open: bool,
    connection_tabs: Vec<ConnectionTab>,
    active_connection: Option<usize>,
    pending_connection: Option<String>,
    search_open: bool,
    search_query: String,
    search_selected: usize,
    search_focus_pending: bool,
    tunnel_shutdown_done: bool,
}

impl NativeApp {
    fn new(runtime: Runtime, state: AppState, logo: egui::TextureHandle) -> Self {
        let (servers, routing, settings_map, status) = runtime.block_on(async {
            let servers = profiles::list_profiles(&state.database)
                .await
                .unwrap_or_default();
            let routing = routing_db::get_routing_profile(&state.database)
                .await
                .unwrap_or(None)
                .unwrap_or_else(RoutingProfile::default_profile);
            let settings_map = settings::list_settings(&state.database)
                .await
                .unwrap_or_default();
            let status = state
                .tunnel_manager
                .lock()
                .await
                .status()
                .await
                .unwrap_or_else(|_| ConnectionSnapshot::disconnected());
            (servers, routing, settings_map, status)
        });
        let selected = servers.first().map(|s| s.id.clone()).unwrap_or_default();
        let original_ip = status.original_public_ip.clone();
        let original_ip_loading = original_ip.is_none();
        let (connection_sender, connection_events) = std::sync::mpsc::channel();
        let (status_sender, status_events) = std::sync::mpsc::channel();
        let (original_ip_sender, original_ip_events) = std::sync::mpsc::channel();
        let (geo_sender, geo_events) = std::sync::mpsc::channel();
        let (osm_tile_sender, osm_tile_events) = std::sync::mpsc::channel();
        let osm_http_client = reqwest::Client::builder()
            .user_agent("SSHPilot/0.1 OpenStreetMap map display")
            .build()
            .expect("create OpenStreetMap tile client");
        let (diagnostic_sender, diagnostic_events) = std::sync::mpsc::channel();
        let (explorer_sender, explorer_events) = std::sync::mpsc::channel();
        if original_ip_loading {
            let services = configured_ip_services(&settings_map);
            let sender = original_ip_sender.clone();
            runtime.spawn(async move {
                let result = fetch_public_ip(&services).await.map_err(|e| e.to_string());
                let _ = sender.send(result);
            });
        }
        let manager = state.tunnel_manager.clone();
        let monitor = status_sender.clone();
        runtime.spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                let result = manager.lock().await.maintain().await;
                if let Ok(snapshot) = result {
                    let _ = monitor.send(snapshot);
                }
            }
        });
        let mut connection_tabs: Vec<ConnectionTab> = settings_map
            .get("connections")
            .or_else(|| settings_map.get("workspaces"))
            .and_then(|value| serde_json::from_str(value).ok())
            .unwrap_or_default();
        if connection_tabs.is_empty() {
            connection_tabs.push(ConnectionTab {
                id: uuid::Uuid::new_v4().to_string(),
                name: "Connection 1".into(),
                profile_id: None,
                page: TabPage::Connection,
            });
        }
        let mut app = Self {
            runtime,
            state,
            logo,
            page: Page::Connection,
            servers,
            selected,
            editing: None,
            editing_port_text: None,
            routing,
            settings: settings_map,
            status,
            original_ip,
            original_ip_loading,
            query: String::new(),
            message: None,
            endpoint: "https://api.ipify.org".into(),
            domain: "example.com".into(),
            diagnostic: None,
            reveal_ips: false,
            delete_target: None,
            confirm_clear_logs: false,
            connection_events,
            connection_sender,
            status_events,
            original_ip_events,
            original_ip_sender,
            geo_events,
            geo_sender,
            geo_request_key: None,
            home_location: None,
            server_location: None,
            geo_loading: false,
            osm_tiles: std::collections::HashMap::new(),
            pending_osm_tiles: std::collections::BTreeSet::new(),
            failed_osm_tiles: std::collections::HashMap::new(),
            osm_tile_events,
            osm_tile_sender,
            osm_tile_slots: std::sync::Arc::new(tokio::sync::Semaphore::new(4)),
            osm_http_client,
            diagnostic_events,
            diagnostic_sender,
            connection_busy: false,
            explorer: None,
            explorer_tabs: Vec::new(),
            explorer_events,
            explorer_sender,
            viewport_sized: false,
            settings_section: 0,
            wizard_state: None,
            about_open: false,
            connection_tabs,
            active_connection: Some(0),
            pending_connection: None,
            search_open: false,
            search_query: String::new(),
            search_selected: 0,
            search_focus_pending: false,
            tunnel_shutdown_done: false,
        };
        app.refresh_geo_locations();
        app
    }

    fn refresh(&mut self) {
        self.servers = self
            .runtime
            .block_on(profiles::list_profiles(&self.state.database))
            .unwrap_or_default();
        self.status = self.runtime.block_on(async {
            self.state
                .tunnel_manager
                .lock()
                .await
                .status()
                .await
                .unwrap_or_else(|_| ConnectionSnapshot::disconnected())
        });
        if !self.servers.iter().any(|s| s.id == self.selected) {
            self.selected = self
                .servers
                .first()
                .map(|s| s.id.clone())
                .unwrap_or_default();
        }
        self.refresh_geo_locations();
    }

    fn refresh_geo_locations(&mut self) {
        let home_ip = self
            .status
            .original_public_ip
            .as_deref()
            .or(self.original_ip.as_deref())
            .map(str::to_owned);
        let server = if connected(&self.status) {
            self.status
                .server
                .as_ref()
                .map(|profile| (profile.hostname.clone(), profile.port))
        } else {
            None
        };
        let key = format!(
            "{}|{}",
            home_ip.as_deref().unwrap_or_default(),
            server
                .as_ref()
                .map(|(host, port)| format!("{host}:{port}"))
                .unwrap_or_default()
        );
        if self.geo_request_key.as_deref() == Some(key.as_str()) {
            return;
        }
        self.geo_request_key = Some(key.clone());
        self.home_location = None;
        self.server_location = None;
        self.geo_loading = home_ip.is_some() || server.is_some();
        if !self.geo_loading {
            return;
        }
        let sender = self.geo_sender.clone();
        self.runtime.spawn(async move {
            let home = match home_ip {
                Some(ip) => lookup_ip_location(&ip).await,
                None => None,
            };
            let server_location = match server {
                Some((host, port)) => {
                    let address = if host.parse::<std::net::IpAddr>().is_ok() {
                        Some(host)
                    } else {
                        tokio::net::lookup_host((host.as_str(), port))
                            .await
                            .ok()
                            .and_then(|mut addresses| addresses.next())
                            .map(|address| address.ip().to_string())
                    };
                    match address {
                        Some(ip) => lookup_ip_location(&ip).await,
                        None => None,
                    }
                }
                None => None,
            };
            let _ = sender.send((key, home, server_location));
        });
    }

    fn refresh_original_ip(&mut self) {
        self.original_ip = None;
        self.original_ip_loading = true;
        let services = configured_ip_services(&self.settings);
        let sender = self.original_ip_sender.clone();
        self.runtime.spawn(async move {
            let result = fetch_public_ip(&services).await.map_err(|e| e.to_string());
            let _ = sender.send(result);
        });
    }

    fn connect(&mut self, id: &str) {
        let Some(server) = self.servers.iter().find(|s| s.id == id).cloned() else {
            return;
        };
        let services = configured_ip_services(&self.settings);
        let manager = self.state.tunnel_manager.clone();
        let routing = self.routing.clone();
        let sender = self.connection_sender.clone();
        self.connection_busy = true;
        self.message = Some("Connecting to SSH server…".into());
        self.runtime.spawn(async move {
            let result = manager
                .lock()
                .await
                .connect(&server, &routing, &services)
                .await
                .map_err(|e| e.to_string());
            let _ = sender.send(result);
        });
    }

    fn disconnect(&mut self) {
        if self.connection_busy {
            return;
        }
        let manager = self.state.tunnel_manager.clone();
        let sender = self.connection_sender.clone();
        self.connection_busy = true;
        self.runtime.spawn(async move {
            let result = manager
                .lock()
                .await
                .disconnect()
                .await
                .map_err(|error| error.to_string());
            let _ = sender.send(result);
        });
    }

    /// Stops the active tunnel and any orphaned sshuttle processes before the
    /// application exits. Safe to call multiple times.
    fn shutdown_tunnel(&mut self) {
        if self.tunnel_shutdown_done {
            return;
        }
        self.tunnel_shutdown_done = true;
        let manager = self.state.tunnel_manager.clone();
        let _ = self.runtime.block_on(async {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                manager.lock().await.disconnect().await
            })
            .await;
        });
        let _ = self
            .runtime
            .block_on(tunnel::sshuttle::cleanup_orphaned_sshuttle_processes());
    }

    fn apply_theme(&mut self, theme: ThemeMode, ctx: &egui::Context) {
        let value = theme.as_setting();
        let result =
            self.runtime
                .block_on(settings::set_setting(&self.state.database, "theme", value));
        if result.is_ok() {
            self.settings.insert("theme".into(), value.to_owned());
            ctx.set_style(app_style(theme));
            ctx.request_repaint();
        }
        #[cfg(target_os = "macos")]
        macos_menu::set_theme_checks(theme);
    }

    fn persist_connections(&self) {
        if let Ok(json) = serde_json::to_string(&self.connection_tabs) {
            let _ = self.runtime.block_on(settings::set_setting(
                &self.state.database,
                "connections",
                &json,
            ));
        }
    }

    fn create_connection(&mut self) {
        self.store_active_tab_page();
        let mut number = self.connection_tabs.len() + 1;
        while self
            .connection_tabs
            .iter()
            .any(|tab| tab.name == format!("Connection {number}"))
        {
            number += 1;
        }
        self.connection_tabs.push(ConnectionTab {
            id: uuid::Uuid::new_v4().to_string(),
            name: format!("Connection {number}"),
            profile_id: None,
            page: TabPage::Connection,
        });
        self.active_connection = Some(self.connection_tabs.len() - 1);
        self.page = Page::Connection;
        self.message = None;
    }

    fn close_connection(&mut self, index: usize) {
        if index >= self.connection_tabs.len() {
            return;
        }
        self.store_active_tab_page();
        let was_active = self.active_connection == Some(index);
        self.connection_tabs.remove(index);
        if self.connection_tabs.is_empty() {
            self.connection_tabs.push(ConnectionTab {
                id: uuid::Uuid::new_v4().to_string(),
                name: "Connection 1".into(),
                profile_id: None,
                page: TabPage::Connection,
            });
            self.active_connection = Some(0);
            self.page = Page::Connection;
        } else if was_active {
            let new_index = index.min(self.connection_tabs.len() - 1);
            self.active_connection = Some(new_index);
            self.restore_active_tab_page();
        } else if let Some(active) = self.active_connection {
            let new_active = if active > index { active - 1 } else { active };
            self.active_connection = Some(new_active.min(self.connection_tabs.len() - 1));
        }
        self.persist_connections();
    }

    fn store_active_tab_page(&mut self) {
        if let Some(index) = self.active_connection {
            if let Some(tab) = self.connection_tabs.get_mut(index) {
                tab.page = TabPage::from(self.page);
            }
        }
    }

    fn restore_active_tab_page(&mut self) {
        let Some(index) = self.active_connection else {
            self.page = Page::Home;
            return;
        };
        let target = self
            .connection_tabs
            .get(index)
            .map(|tab| tab.page)
            .unwrap_or(TabPage::Connection);
        match target {
            TabPage::Explorer => {
                if let Some(profile) = self.active_tab_profile() {
                    self.open_explorer(profile);
                } else {
                    self.page = Page::Connection;
                    if let Some(tab) = self.connection_tabs.get_mut(index) {
                        tab.page = TabPage::Connection;
                    }
                }
            }
            other => self.page = Page::from(other),
        }
    }

    fn assign_profile_to_connection(&mut self, connection_id: &str, profile_id: &str) {
        let name = self
            .servers
            .iter()
            .find(|server| server.id == profile_id)
            .map(|server| server.name.clone());
        if let Some(connection) = self
            .connection_tabs
            .iter_mut()
            .find(|tab| tab.id == connection_id)
        {
            connection.profile_id = Some(profile_id.to_owned());
            if let Some(name) = name {
                connection.name = name;
            }
            self.persist_connections();
        }
    }

    fn assign_profile_to_active_connection(&mut self, profile_id: &str) {
        let connection_id = self
            .active_connection
            .and_then(|index| self.connection_tabs.get(index).map(|tab| tab.id.clone()));
        if let Some(connection_id) = connection_id {
            self.assign_profile_to_connection(&connection_id, profile_id);
        }
    }

    fn active_tab_profile(&self) -> Option<ServerProfile> {
        let tab = self.connection_tabs.get(self.active_connection?)?;
        let profile_id = tab.profile_id.as_deref()?;
        self.servers
            .iter()
            .find(|server| server.id == profile_id)
            .cloned()
    }

    fn open_search(&mut self) {
        self.search_open = true;
        self.search_focus_pending = true;
        self.search_selected = 0;
    }

    fn select_search_result(&mut self, profile: &ServerProfile) {
        self.assign_profile_to_active_connection(&profile.id);
        self.search_open = false;
        self.search_query.clear();
        self.search_selected = 0;
        self.page = Page::Connection;
    }

    fn render_search_modal(&mut self, ctx: &egui::Context) {
        if !self.search_open {
            return;
        }
        let screen = ctx.screen_rect();

        // Filter tunnels by every whitespace-separated term.
        let query = self.search_query.trim().to_lowercase();
        let terms: Vec<&str> = query.split_whitespace().collect();
        let results: Vec<ServerProfile> = self
            .servers
            .iter()
            .filter(|profile| {
                if terms.is_empty() {
                    return true;
                }
                let haystack = format!(
                    "{} {} {} {}",
                    profile.name,
                    profile.hostname,
                    profile.username,
                    profile.tags.join(" ")
                )
                .to_lowercase();
                terms.iter().all(|term| haystack.contains(term))
            })
            .cloned()
            .collect();
        if self.search_selected >= results.len() {
            self.search_selected = results.len().saturating_sub(1);
        }

        let modal_width = 580.0;
        let modal_response = egui::Modal::new(egui::Id::new("search_modal"))
            .backdrop_color(Color32::from_black_alpha(150))
            .frame(
                egui::Frame::new()
                    .fill(app_color(24, 24, 24))
                    .stroke(Stroke::new(1.0_f32, app_color(54, 54, 54)))
                    .corner_radius(14)
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 10],
                        blur: 32,
                        spread: 0,
                        color: Color32::from_black_alpha(130),
                    }),
            )
            .area(
                egui::Modal::default_area(egui::Id::new("search_modal"))
                    .anchor(egui::Align2::CENTER_TOP, [0.0, screen.height() * 0.13]),
            )
            .show(ctx, |ui| {
                ui.set_width(modal_width);
                // ----- search input (uniformly padded section) -----
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(16, 13))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (icon_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::hover());
                            let lens = icon_rect.center() - Vec2::new(1.5, 1.5);
                            let icon_stroke = Stroke::new(1.8_f32, app_color(150, 150, 150));
                            ui.painter().circle_stroke(lens, 5.0, icon_stroke);
                            ui.painter().line_segment(
                                [lens + Vec2::new(3.6, 3.6), icon_rect.max - Vec2::splat(1.0)],
                                icon_stroke,
                            );
                            ui.add_space(10.0);
                            let edit = egui::TextEdit::singleline(&mut self.search_query)
                                .frame(false)
                                .hint_text(
                                    RichText::new("Search tunnels…").color(placeholder_color()),
                                )
                                .desired_width((ui.available_width() - 34.0).max(40.0))
                                .text_color(app_color(238, 238, 238));
                            let response = ui.add(edit);
                            if self.search_focus_pending {
                                response.request_focus();
                                self.search_focus_pending = false;
                            }
                            if response.changed() {
                                self.search_selected = 0;
                            }
                            ui.add_space(8.0);
                            // "esc" hint as a kbd-style badge, flush right.
                            let (esc_rect, _) =
                                ui.allocate_exact_size(Vec2::new(26.0, 18.0), egui::Sense::hover());
                            ui.painter().rect(
                                esc_rect,
                                egui::CornerRadius::same(4),
                                app_color(34, 34, 34),
                                Stroke::new(1.0_f32, app_color(54, 54, 54)),
                                egui::StrokeKind::Inside,
                            );
                            ui.painter().text(
                                esc_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "esc",
                                egui::FontId::monospace(9.0),
                                app_color(150, 150, 150),
                            );
                        });
                    });
                // ----- divider -----
                let (sep_rect, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), 1.0),
                    egui::Sense::hover(),
                );
                ui.painter().hline(
                    sep_rect.x_range(),
                    sep_rect.min.y,
                    Stroke::new(1.0_f32, app_color(38, 38, 38)),
                );
                // ----- results -----
                if results.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(22.0);
                        ui.label(
                            RichText::new(if terms.is_empty() {
                                "No saved tunnels yet"
                            } else {
                                "No tunnels match your search"
                            })
                            .monospace()
                            .size(12.0)
                            .color(app_color(140, 140, 140)),
                        );
                        ui.add_space(22.0);
                    });
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt(egui::Id::new("search_results"))
                        .max_height(326.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            // The inner ui width already excludes the scrollbar
                            // gutter when the bar is visible.
                            let row_width = ui.available_width();
                            ui.add_space(6.0);
                            for (index, profile) in results.iter().enumerate() {
                                let selected = index == self.search_selected;
                                let (rect, response) = ui.allocate_exact_size(
                                    Vec2::new(row_width, 48.0),
                                    egui::Sense::click(),
                                );
                                if response.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                let pill = rect.shrink2(Vec2::new(8.0, 2.0));
                                if selected || response.hovered() {
                                    ui.painter().rect_filled(
                                        pill,
                                        egui::CornerRadius::same(8),
                                        if selected {
                                            app_color(46, 46, 46)
                                        } else {
                                            app_color(33, 33, 33)
                                        },
                                    );
                                }
                                let is_live = connected(&self.status)
                                    && self
                                        .status
                                        .server
                                        .as_ref()
                                        .is_some_and(|active| active.id == profile.id);
                                let painter = ui.painter().with_clip_rect(rect);
                                // 16px inset from the pill edge, vertically
                                // centered as a two-line block.
                                let dot_center = egui::pos2(rect.left() + 24.0, rect.center().y);
                                painter.circle_filled(
                                    dot_center,
                                    3.0,
                                    if is_live {
                                        app_color(78, 222, 163)
                                    } else {
                                        app_color(96, 96, 96)
                                    },
                                );
                                let text_x = rect.left() + 40.0;
                                let text_max_width = (rect.right() - 24.0 - text_x).max(0.0);
                                let name_galley = egui::WidgetText::from(
                                    RichText::new(profile.name.clone())
                                        .monospace()
                                        .size(13.0)
                                        .strong(),
                                )
                                .into_galley(
                                    ui,
                                    Some(egui::TextWrapMode::Truncate),
                                    text_max_width,
                                    egui::TextStyle::Monospace,
                                );
                                let sub_galley = egui::WidgetText::from(
                                    RichText::new(format!(
                                        "{}@{}:{}",
                                        profile.username,
                                        mask_ip_text(&profile.hostname, self.reveal_ips),
                                        profile.port
                                    ))
                                    .monospace()
                                    .size(10.5),
                                )
                                .into_galley(
                                    ui,
                                    Some(egui::TextWrapMode::Truncate),
                                    text_max_width,
                                    egui::TextStyle::Monospace,
                                );
                                let gap = 4.0;
                                let block_h = name_galley.size().y + gap + sub_galley.size().y;
                                let top = rect.center().y - block_h * 0.5;
                                painter.galley_with_override_text_color(
                                    egui::pos2(text_x, top),
                                    name_galley,
                                    app_color(237, 237, 237),
                                );
                                painter.galley_with_override_text_color(
                                    egui::pos2(text_x, top + block_h - sub_galley.size().y),
                                    sub_galley,
                                    app_color(140, 140, 140),
                                );
                                if response.clicked() {
                                    self.select_search_result(profile);
                                }
                            }
                            ui.add_space(6.0);
                        });
                }
                // ----- divider -----
                let (sep2_rect, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), 1.0),
                    egui::Sense::hover(),
                );
                ui.painter().hline(
                    sep2_rect.x_range(),
                    sep2_rect.min.y,
                    Stroke::new(1.0_f32, app_color(38, 38, 38)),
                );
                // ----- footer (padded section) -----
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(16, 10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} tunnel{}",
                                    results.len(),
                                    if results.len() == 1 { "" } else { "s" }
                                ))
                                .monospace()
                                .size(10.0)
                                .color(app_color(120, 120, 120)),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new("↑↓ navigate   ↵ select   esc close")
                                            .monospace()
                                            .size(10.0)
                                            .color(app_color(120, 120, 120)),
                                    );
                                },
                            );
                        });
                    });
            });
        if modal_response.should_close() {
            self.search_open = false;
        }

        // ----- keyboard navigation -----
        if !results.is_empty() {
            if ctx.input(|input| input.key_pressed(egui::Key::ArrowDown)) {
                self.search_selected = (self.search_selected + 1).min(results.len() - 1);
            }
            if ctx.input(|input| input.key_pressed(egui::Key::ArrowUp)) {
                self.search_selected = self.search_selected.saturating_sub(1);
            }
            if ctx.input(|input| input.key_pressed(egui::Key::Enter)) {
                if let Some(profile) = results.get(self.search_selected) {
                    self.select_search_result(profile);
                }
            }
        }
    }

    fn open_explorer(&mut self, profile: ServerProfile) {
        if self
            .explorer
            .as_ref()
            .is_some_and(|tab| tab.profile.id == profile.id)
        {
            self.page = Page::Explorer;
            return;
        }
        if let Some(index) = self
            .explorer_tabs
            .iter()
            .position(|tab| tab.profile.id == profile.id)
        {
            if let Some(current) = self.explorer.take() {
                self.explorer_tabs.push(current);
            }
            self.explorer = Some(self.explorer_tabs.remove(index));
            self.page = Page::Explorer;
            self.refresh_local_files();
            self.refresh_remote_files(None);
            return;
        }
        if let Some(current) = self.explorer.take() {
            self.explorer_tabs.push(current);
        }
        let local_path = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
            .to_string_lossy()
            .into_owned();
        let layout: ExplorerLayout = self
            .settings
            .get("explorer_layout")
            .and_then(|value| serde_json::from_str(value).ok())
            .unwrap_or_default();
        self.explorer = Some(FileExplorerUi {
            profile,
            local_path: local_path.clone(),
            remote_path: String::new(),
            local_entries: Vec::new(),
            remote_entries: Vec::new(),
            local_loaded_path: None,
            remote_loaded_path: None,
            local_selected: Default::default(),
            remote_selected: Default::default(),
            local_error: None,
            remote_error: None,
            pending_host_key: None,
            loading_local: true,
            loading_remote: true,
            transfers: Vec::new(),
            next_transfer_id: 1,
            dialog: None,
            split_ratio: layout.split_ratio.clamp(0.2, 0.8),
            active_remote: false,
            local_anchor: None,
            remote_anchor: None,
            local_sort: FileSort {
                column: FileSortColumn::Name,
                descending: false,
            },
            remote_sort: FileSort {
                column: FileSortColumn::Name,
                descending: false,
            },
            local_request: 0,
            remote_request: 0,
            transfers_expanded: false,
            local_history: vec![PathBuf::from(&local_path)],
            local_history_pos: 0,
            remote_history: Vec::new(),
            remote_history_pos: 0,
            local_show_hidden: layout.local_show_hidden,
            remote_show_hidden: layout.remote_show_hidden,
            local_filter: String::new(),
            remote_filter: String::new(),
            local_filter_open: false,
            remote_filter_open: false,
            local_edit_path: false,
            remote_edit_path: false,
            local_rename: None,
            remote_rename: None,
            vertical_split: layout.vertical_split,
            local_collapsed: layout.local_collapsed,
            remote_collapsed: layout.remote_collapsed,
        });
        self.page = Page::Explorer;
        self.refresh_local_files();
        self.refresh_remote_files(None);
    }

    fn persist_explorer_layout(&self) {
        let Some(explorer) = self.explorer.as_ref() else {
            return;
        };
        let layout = ExplorerLayout {
            split_ratio: explorer.split_ratio,
            vertical_split: explorer.vertical_split,
            local_collapsed: explorer.local_collapsed,
            remote_collapsed: explorer.remote_collapsed,
            local_show_hidden: explorer.local_show_hidden,
            remote_show_hidden: explorer.remote_show_hidden,
        };
        if let Ok(json) = serde_json::to_string(&layout) {
            let _ = self.runtime.block_on(settings::set_setting(
                &self.state.database,
                "explorer_layout",
                &json,
            ));
        }
    }

    fn refresh_local_files(&mut self) {
        let Some(explorer) = self.explorer.as_mut() else {
            return;
        };
        explorer.loading_local = true;
        explorer.local_request = explorer.local_request.wrapping_add(1);
        let request = explorer.local_request;
        let path = PathBuf::from(&explorer.local_path);
        let requested_path = path.clone();
        let profile_id = explorer.profile.id.clone();
        let sender = self.explorer_sender.clone();
        self.runtime.spawn_blocking(move || {
            let result = files::list_local(&path).map_err(|error| error.to_string());
            let _ = sender.send(ExplorerEvent::Local(
                profile_id,
                request,
                requested_path,
                result,
            ));
        });
    }

    fn refresh_remote_files(&mut self, accepted: Option<files::PendingHostKey>) {
        let Some(explorer) = self.explorer.as_mut() else {
            return;
        };
        explorer.loading_remote = true;
        explorer.remote_error = None;
        explorer.remote_request = explorer.remote_request.wrapping_add(1);
        let request = explorer.remote_request;
        let profile = explorer.profile.clone();
        let path = (!explorer.remote_path.is_empty()).then(|| PathBuf::from(&explorer.remote_path));
        let profile_id = explorer.profile.id.clone();
        let data_dir = app_data_dir();
        let sender = self.explorer_sender.clone();
        self.runtime.spawn_blocking(move || {
            let result =
                files::list_remote(&profile, &data_dir, path.as_deref(), accepted.as_ref());
            let _ = sender.send(ExplorerEvent::Remote(profile_id, request, path, result));
        });
    }

    fn transfer_selected(&mut self, upload: bool) {
        let Some(explorer) = self.explorer.as_mut() else {
            return;
        };
        let sources = if upload {
            explorer.local_selected.iter().cloned().collect::<Vec<_>>()
        } else {
            explorer.remote_selected.iter().cloned().collect::<Vec<_>>()
        };
        if sources.is_empty() {
            return;
        }
        let profile = explorer.profile.clone();
        let profile_id = profile.id.clone();
        let local_dir = PathBuf::from(&explorer.local_path);
        let remote_dir = PathBuf::from(&explorer.remote_path);
        let data_dir = app_data_dir();
        let sender = self.explorer_sender.clone();
        for source in sources {
            let name = source
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let target = if upload {
                remote_dir.clone()
            } else {
                local_dir.clone()
            };
            let progress = files::TransferProgress::new(0);
            let job_id = explorer.next_transfer_id;
            explorer.next_transfer_id += 1;
            explorer.transfers.push(TransferJob {
                id: job_id,
                name,
                upload,
                operation: false,
                source: source.clone(),
                target: target.clone(),
                state: TransferJobState::Running,
                started: std::time::Instant::now(),
                progress: Some(progress.clone()),
                message: None,
            });
            let profile = profile.clone();
            let data_dir = data_dir.clone();
            let sender = sender.clone();
            let profile_id = profile_id.clone();
            self.runtime.spawn_blocking(move || {
                let result = if upload {
                    files::upload_path(&profile, &data_dir, &source, &target, Some(&progress))
                        .map(|destination| format!("Uploaded to {}", destination.display()))
                } else {
                    files::download_path(&profile, &data_dir, &source, &target, Some(&progress))
                        .map(|destination| format!("Downloaded to {}", destination.display()))
                };
                let _ = sender.send(ExplorerEvent::Transfer(
                    profile_id,
                    job_id,
                    result.map_err(|error| error.to_string()),
                ));
            });
        }
        if explorer.transfers.len() > 50 {
            let overflow = explorer.transfers.len() - 50;
            explorer.transfers.drain(..overflow);
        }
    }

    fn open_file_dialog_from_action(&mut self, remote: bool, actions: &FilePaneActions) {
        let kind = if actions.new_folder {
            Some(FileDialogKind::NewFolder)
        } else if actions.move_items {
            Some(FileDialogKind::Move)
        } else if actions.delete {
            Some(FileDialogKind::Delete)
        } else {
            None
        };
        let Some(kind) = kind else { return };
        if let Some(explorer) = self.explorer.as_mut() {
            let selected = if remote {
                &explorer.remote_selected
            } else {
                &explorer.local_selected
            };
            let paths = selected.iter().cloned().collect::<Vec<_>>();
            let name = if kind == FileDialogKind::Move {
                if remote {
                    explorer.remote_path.clone()
                } else {
                    explorer.local_path.clone()
                }
            } else {
                String::new()
            };
            let parent = if remote {
                PathBuf::from(&explorer.remote_path)
            } else {
                PathBuf::from(&explorer.local_path)
            };
            explorer.dialog = Some(FileExplorerDialog {
                kind,
                remote,
                paths,
                name,
                parent,
                destination: String::new(),
                size: 0,
                error: None,
            });
        }
    }

    fn open_download_dialog(&mut self, source: PathBuf, size: u64) {
        let Some(explorer) = self.explorer.as_mut() else {
            return;
        };
        let name = source
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| source.display().to_string());
        let destination = if !explorer.local_path.trim().is_empty() {
            explorer.local_path.clone()
        } else {
            default_download_dir()
        };
        explorer.dialog = Some(FileExplorerDialog {
            kind: FileDialogKind::Download,
            remote: true,
            paths: vec![source],
            name,
            parent: PathBuf::from(&explorer.remote_path),
            destination,
            size,
            error: None,
        });
    }

    fn render_download_dialog(&mut self, ctx: &egui::Context) {
        let Some((source, mut destination, size, mut error, profile_name)) =
            self.explorer.as_ref().and_then(|explorer| {
                let dialog = explorer.dialog.as_ref()?;
                if dialog.kind != FileDialogKind::Download {
                    return None;
                }
                Some((
                    dialog.paths.first().cloned().unwrap_or_default(),
                    dialog.destination.clone(),
                    dialog.size,
                    dialog.error.clone(),
                    explorer.profile.name.clone(),
                ))
            })
        else {
            return;
        };
        let name = source
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| source.display().to_string());
        let mut choose_folder = false;
        let mut confirm = false;
        let mut cancel = false;
        let modal_response = egui::Modal::new(egui::Id::new("explorer-download-modal"))
            .backdrop_color(Color32::from_black_alpha(150))
            .frame(
                egui::Frame::new()
                    .fill(app_color(24, 24, 24))
                    .stroke(Stroke::new(1.0_f32, app_color(54, 54, 54)))
                    .corner_radius(14)
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 12],
                        blur: 40,
                        spread: 0,
                        color: Color32::from_black_alpha(140),
                    })
                    .inner_margin(egui::Margin::same(20)),
            )
            .show(ctx, |ui| {
                ui.set_width(480.0);
                ui.horizontal(|ui| {
                    let (badge_rect, _) =
                        ui.allocate_exact_size(Vec2::splat(40.0), egui::Sense::hover());
                    ui.painter().rect_filled(
                        badge_rect,
                        egui::CornerRadius::same(11),
                        app_color(33, 33, 33),
                    );
                    icon_download(ui.painter(), badge_rect.center(), app_color(245, 177, 92));
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("Download file")
                                .size(15.0)
                                .strong()
                                .color(app_color(237, 237, 237)),
                        );
                        ui.add_space(1.0);
                        ui.label(
                            RichText::new(format!("From {profile_name}"))
                                .size(11.0)
                                .color(app_color(150, 150, 150)),
                        );
                    });
                });
                ui.add_space(16.0);
                let preview_entry = files::Entry {
                    path: source.clone(),
                    name: name.clone(),
                    is_dir: false,
                    is_symlink: false,
                    size,
                    modified: None,
                };
                egui::Frame::new()
                    .fill(app_color(17, 17, 17))
                    .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
                    .corner_radius(10)
                    .inner_margin(egui::Margin::symmetric(14, 12))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (icon_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(26.0), egui::Sense::hover());
                            paint_file_icon(
                                ui.painter(),
                                egui::Rect::from_center_size(icon_rect.center(), Vec2::splat(20.0)),
                                &preview_entry,
                            );
                            ui.add_space(6.0);
                            let size_width = if size > 0 { 68.0 } else { 0.0 };
                            let text_width = (ui.available_width() - size_width - 6.0).max(80.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(text_width, 0.0),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    ui.set_width(text_width);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&name)
                                                .monospace()
                                                .size(12.5)
                                                .strong()
                                                .color(app_color(232, 232, 232)),
                                        )
                                        .truncate(),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(source.display().to_string())
                                                .monospace()
                                                .size(10.5)
                                                .color(app_color(140, 140, 140)),
                                        )
                                        .truncate(),
                                    );
                                },
                            );
                            if size > 0 {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            RichText::new(format_file_size(size))
                                                .monospace()
                                                .size(10.5)
                                                .color(app_color(150, 150, 150)),
                                        );
                                    },
                                );
                            }
                        });
                    });
                ui.add_space(16.0);
                ui.label(
                    RichText::new("Save to folder")
                        .size(11.5)
                        .strong()
                        .color(app_color(180, 180, 180)),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let edit_width = (ui.available_width() - 100.0).max(120.0);
                    let edit = egui::TextEdit::singleline(&mut destination)
                        .font(egui::TextStyle::Monospace)
                        .hint_text(
                            RichText::new("Choose a destination folder…")
                                .color(placeholder_color()),
                        )
                        .desired_width(edit_width);
                    if ui.add(edit).changed() {
                        error = None;
                    }
                    let choose = ui.add(
                        egui::Button::new(
                            RichText::new("Choose…")
                                .size(12.0)
                                .color(app_color(224, 224, 224)),
                        )
                        .fill(app_color(32, 32, 32))
                        .stroke(Stroke::new(1.0_f32, app_color(54, 54, 54)))
                        .corner_radius(8)
                        .min_size(Vec2::new(88.0, 30.0)),
                    );
                    if choose
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        choose_folder = true;
                    }
                });
                ui.add_space(8.0);
                if let Some(message) = &error {
                    ui.label(
                        RichText::new(message)
                            .size(11.0)
                            .color(app_color(238, 128, 118)),
                    );
                } else {
                    let trimmed = destination.trim();
                    let note = if trimmed.is_empty() {
                        "Choose where to save this file.".to_owned()
                    } else {
                        format!("Saves to {}", PathBuf::from(trimmed).join(&name).display())
                    };
                    ui.add(
                        egui::Label::new(
                            RichText::new(note)
                                .monospace()
                                .size(10.5)
                                .color(app_color(140, 140, 140)),
                        )
                        .truncate(),
                    );
                }
                ui.add_space(16.0);
                let (sep_rect, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), 1.0),
                    egui::Sense::hover(),
                );
                ui.painter().hline(
                    sep_rect.x_range(),
                    sep_rect.min.y,
                    Stroke::new(1.0_f32, app_color(38, 38, 38)),
                );
                ui.add_space(12.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let download = ui.add(
                        egui::Button::new(
                            RichText::new("Download")
                                .strong()
                                .color(app_color(35, 35, 35)),
                        )
                        .fill(app_color(210, 210, 210))
                        .stroke(Stroke::NONE)
                        .corner_radius(8)
                        .min_size(Vec2::new(104.0, 32.0)),
                    );
                    if download
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        confirm = true;
                    }
                    ui.add_space(8.0);
                    let cancel_button = ui.add(
                        egui::Button::new(
                            RichText::new("Cancel")
                                .size(12.0)
                                .color(app_color(220, 220, 220)),
                        )
                        .fill(app_color(30, 30, 30))
                        .stroke(Stroke::new(1.0_f32, app_color(54, 54, 54)))
                        .corner_radius(8)
                        .min_size(Vec2::new(88.0, 32.0)),
                    );
                    if cancel_button
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        cancel = true;
                    }
                });
            });
        if modal_response.should_close() {
            cancel = true;
        }
        if choose_folder {
            let mut picker = rfd::FileDialog::new();
            let current = PathBuf::from(destination.trim());
            if current.is_dir() {
                picker = picker.set_directory(&current);
            }
            if let Some(folder) = picker.pick_folder() {
                destination = folder.to_string_lossy().into_owned();
                error = None;
            }
        }
        if ctx.input(|input| input.key_pressed(egui::Key::Enter)) && !choose_folder {
            confirm = true;
        }
        if cancel {
            if let Some(explorer) = self.explorer.as_mut() {
                explorer.dialog = None;
            }
            return;
        }
        if confirm {
            let trimmed = destination.trim();
            let validation = if trimmed.is_empty() {
                Some("Choose a destination folder.".to_owned())
            } else if !Path::new(trimmed).is_dir() {
                Some(format!("Folder does not exist: {trimmed}"))
            } else {
                None
            };
            if let Some(message) = validation {
                error = Some(message);
            } else {
                if let Some(explorer) = self.explorer.as_mut() {
                    if let Some(dialog) = explorer.dialog.as_mut() {
                        dialog.destination = trimmed.to_owned();
                        dialog.error = None;
                    }
                }
                self.execute_file_dialog();
                return;
            }
        }
        if let Some(explorer) = self.explorer.as_mut() {
            if let Some(dialog) = explorer.dialog.as_mut() {
                dialog.destination = destination;
                dialog.error = error;
            }
        }
    }

    fn execute_file_dialog(&mut self) {
        let Some(explorer) = self.explorer.as_mut() else {
            return;
        };
        let Some(dialog) = explorer.dialog.take() else {
            return;
        };
        let profile = explorer.profile.clone();
        let profile_id = profile.id.clone();
        let data_dir = app_data_dir();
        let sender = self.explorer_sender.clone();
        let is_download = dialog.kind == FileDialogKind::Download;
        let job_name = match dialog.kind {
            FileDialogKind::NewFolder => "Create folder".to_owned(),
            FileDialogKind::Move => "Move items".to_owned(),
            FileDialogKind::Delete => "Delete items".to_owned(),
            FileDialogKind::Download => dialog.name.clone(),
        };
        let job_id = explorer.next_transfer_id;
        explorer.next_transfer_id += 1;
        let progress = is_download.then(|| files::TransferProgress::new(0));
        let target = if is_download {
            PathBuf::from(dialog.destination.trim())
        } else {
            dialog.paths.first().cloned().unwrap_or_default()
        };
        explorer.transfers.push(TransferJob {
            id: job_id,
            name: job_name,
            upload: !is_download,
            operation: !is_download,
            source: if is_download {
                dialog.paths.first().cloned().unwrap_or_default()
            } else {
                dialog.parent.clone()
            },
            target,
            state: TransferJobState::Running,
            started: std::time::Instant::now(),
            progress: progress.clone(),
            message: None,
        });
        if explorer.transfers.len() > 50 {
            let overflow = explorer.transfers.len() - 50;
            explorer.transfers.drain(..overflow);
        }
        self.runtime.spawn_blocking(move || {
            let result = (|| -> Result<String, String> {
                match dialog.kind {
                    FileDialogKind::NewFolder => {
                        let destination = dialog.parent.join(&dialog.name);
                        if dialog.remote {
                            files::make_remote_dir(&profile, &data_dir, &destination)
                                .map_err(|error| error.to_string())?;
                        } else {
                            files::create_local_dir(&destination)
                                .map_err(|error| error.to_string())?;
                        }
                        Ok(format!("Created folder {}.", destination.display()))
                    }
                    FileDialogKind::Move => {
                        let source = dialog
                            .paths
                            .first()
                            .ok_or_else(|| "Select an item first.".to_owned())?;
                        let mut moved = 0;
                        for source in &dialog.paths {
                            let destination = PathBuf::from(&dialog.name).join(
                                source
                                    .file_name()
                                    .ok_or_else(|| "Invalid item name.".to_owned())?,
                            );
                            if dialog.remote {
                                files::rename_remote(&profile, &data_dir, source, &destination)
                                    .map_err(|error| error.to_string())?;
                            } else {
                                files::rename_local(source, &destination)
                                    .map_err(|error| error.to_string())?;
                            }
                            moved += 1;
                        }
                        Ok(if moved == 1 {
                            format!("Moved {}.", source.display())
                        } else {
                            format!("Moved {moved} items.")
                        })
                    }
                    FileDialogKind::Delete => {
                        for path in &dialog.paths {
                            if dialog.remote {
                                files::delete_remote(&profile, &data_dir, path)
                                    .map_err(|error| error.to_string())?;
                            } else {
                                files::delete_local(path).map_err(|error| error.to_string())?;
                            }
                        }
                        Ok(format!("Deleted {} item(s).", dialog.paths.len()))
                    }
                    FileDialogKind::Download => {
                        let source = dialog
                            .paths
                            .first()
                            .ok_or_else(|| "Select an item first.".to_owned())?;
                        let destination_dir = PathBuf::from(dialog.destination.trim());
                        if !destination_dir.is_dir() {
                            return Err(format!(
                                "Destination folder does not exist: {}",
                                destination_dir.display()
                            ));
                        }
                        let destination = files::download_path(
                            &profile,
                            &data_dir,
                            source,
                            &destination_dir,
                            progress.as_deref(),
                        )
                        .map_err(|error| error.to_string())?;
                        Ok(format!("Downloaded to {}", destination.display()))
                    }
                }
            })();
            let _ = sender.send(ExplorerEvent::Transfer(profile_id, job_id, result));
        });
    }

    fn start_drop_transfer(&mut self, drop: FileDrop) {
        let Some(explorer) = self.explorer.as_mut() else {
            return;
        };
        if drop.payload.remote == drop.target_remote {
            return;
        }
        let profile = explorer.profile.clone();
        let profile_id = profile.id.clone();
        let source = drop.payload.path;
        let target = drop.target_dir;
        let upload = !drop.payload.remote;
        let name = source
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let progress = files::TransferProgress::new(0);
        let job_id = explorer.next_transfer_id;
        explorer.next_transfer_id += 1;
        explorer.transfers.push(TransferJob {
            id: job_id,
            name,
            upload,
            operation: false,
            source: source.clone(),
            target: target.clone(),
            state: TransferJobState::Running,
            started: std::time::Instant::now(),
            progress: Some(progress.clone()),
            message: None,
        });
        if explorer.transfers.len() > 50 {
            let overflow = explorer.transfers.len() - 50;
            explorer.transfers.drain(..overflow);
        }
        let data_dir = app_data_dir();
        let sender = self.explorer_sender.clone();
        self.runtime.spawn_blocking(move || {
            let result = if upload {
                files::upload_path(&profile, &data_dir, &source, &target, Some(&progress))
            } else {
                files::download_path(&profile, &data_dir, &source, &target, Some(&progress))
            }
            .map(|destination| format!("Copied {} to {}.", source.display(), destination.display()))
            .map_err(|error| error.to_string());
            let _ = sender.send(ExplorerEvent::Transfer(profile_id, job_id, result));
        });
    }

    fn save_server(&mut self) {
        if let Some(server) = self.editing.clone() {
            if server.name.trim().is_empty()
                || server.hostname.trim().is_empty()
                || server.username.trim().is_empty()
                || server.port == 0
            {
                self.message =
                    Some("Tunnel name, host, username, and a valid port are required.".into());
                return;
            }
            if matches!(server.auth_method, AuthMethod::PrivateKey)
                && server
                    .private_key_path
                    .as_deref()
                    .is_none_or(|path| !ssh::client::expand_home(path).is_file())
            {
                self.message = Some("Select an existing private key file.".into());
                return;
            }
            let result = self
                .runtime
                .block_on(profiles::upsert_profile(&self.state.database, &server));
            self.message = Some(
                result
                    .as_ref()
                    .map(|_| "Tunnel profile saved.".to_owned())
                    .unwrap_or_else(|e| e.to_string()),
            );
            if result.is_ok() {
                self.selected = server.id.clone();
                if let Some(connection_id) = self.pending_connection.clone() {
                    self.assign_profile_to_connection(&connection_id, &server.id);
                    self.pending_connection = None;
                    self.page = Page::Connection;
                }
                self.editing = None;
                self.refresh();
            }
        }
    }
}

impl Drop for NativeApp {
    fn drop(&mut self) {
        self.shutdown_tunnel();
    }
}

impl eframe::App for NativeApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shutdown_tunnel();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        #[cfg(unix)]
        if SHUTDOWN_REQUESTED.load(Ordering::SeqCst) && !self.tunnel_shutdown_done {
            self.shutdown_tunnel();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if !self.viewport_sized {
            self.viewport_sized = true;
            let monitor_size = ctx
                .input(|input| input.viewport().monitor_size)
                .unwrap_or_else(|| ctx.screen_rect().size());
            let size = Vec2::new(
                (monitor_size.x * 0.75).max(1000.0).round(),
                (monitor_size.y * 0.75).max(680.0).round(),
            );
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
            if let Some(command) = egui::ViewportCommand::center_on_screen(ctx) {
                ctx.send_viewport_cmd(command);
            }
        }
        #[cfg(target_os = "macos")]
        while let Some(action) = macos_menu::poll_action() {
            match action {
                macos_menu::MenuAction::About => self.about_open = true,
                macos_menu::MenuAction::Settings => {
                    self.about_open = false;
                    self.page = Page::Settings;
                }
                macos_menu::MenuAction::Theme(theme) => self.apply_theme(theme, ctx),
            }
        }
        if !self.search_open
            && ctx.input(|input| input.key_pressed(egui::Key::K) && input.modifiers.command)
        {
            self.open_search();
        }
        let theme = ThemeMode::from_setting(
            self.settings
                .get("theme")
                .map(|value| value.as_str())
                .unwrap_or("dark"),
        );
        if current_theme() != theme {
            ctx.set_style(app_style(theme));
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
        while let Ok(snapshot) = self.status_events.try_recv() {
            self.status = snapshot;
            self.refresh_geo_locations();
        }
        if let Ok(result) = self.connection_events.try_recv() {
            self.connection_busy = false;
            self.message = result
                .as_ref()
                .err()
                .map(|error| format!("Connection failed: {error}"));
            if let Ok(snapshot) = result {
                self.status = snapshot;
            }
            self.refresh();
        }
        if let Ok(result) = self.original_ip_events.try_recv() {
            self.original_ip_loading = false;
            match result {
                Ok(ip) => {
                    self.original_ip = Some(ip);
                }
                Err(_) => {
                    self.original_ip = None;
                }
            }
            self.refresh_geo_locations();
        }
        while let Ok((key, home, server)) = self.geo_events.try_recv() {
            if self.geo_request_key.as_deref() == Some(key.as_str()) {
                self.home_location = home;
                self.server_location = server;
                self.geo_loading = false;
            }
        }
        while let Ok(event) = self.osm_tile_events.try_recv() {
            self.pending_osm_tiles.remove(&event.key);
            match event.image {
                Some(image) => {
                    self.failed_osm_tiles.remove(&event.key);
                    let name = format!("osm-tile-{}-{}-{}", event.key.0, event.key.1, event.key.2);
                    let texture = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
                    self.osm_tiles.insert(event.key, texture);
                }
                None => {
                    self.failed_osm_tiles
                        .insert(event.key, std::time::Instant::now());
                }
            }
            ctx.request_repaint();
        }
        while let Ok(message) = self.diagnostic_events.try_recv() {
            self.diagnostic = Some(message);
        }
        let mut refresh_after_transfer = false;
        while let Ok(event) = self.explorer_events.try_recv() {
            match event {
                ExplorerEvent::Local(profile_id, request, path, result) => {
                    let Some(explorer) =
                        find_explorer_mut(&mut self.explorer, &mut self.explorer_tabs, &profile_id)
                    else {
                        continue;
                    };
                    if request != explorer.local_request
                        || path != PathBuf::from(&explorer.local_path)
                    {
                        continue;
                    }
                    explorer.loading_local = false;
                    match result {
                        Ok(entries) => {
                            explorer.local_entries = entries;
                            explorer.local_loaded_path = Some(explorer.local_path.clone());
                            explorer.local_error = None;
                            explorer.local_selected.clear();
                        }
                        Err(error) => explorer.local_error = Some(error),
                    }
                }
                ExplorerEvent::Remote(profile_id, request, path, result) => {
                    let Some(explorer) =
                        find_explorer_mut(&mut self.explorer, &mut self.explorer_tabs, &profile_id)
                    else {
                        continue;
                    };
                    if request != explorer.remote_request
                        || path
                            .as_deref()
                            .is_some_and(|path| path != Path::new(&explorer.remote_path))
                        || (path.is_none() && !explorer.remote_path.is_empty())
                    {
                        continue;
                    }
                    explorer.loading_remote = false;
                    match result {
                        Ok((home, entries)) => {
                            if explorer.remote_path.is_empty() {
                                explorer.remote_path = home;
                            }
                            explorer.remote_entries = entries;
                            explorer.remote_loaded_path = Some(explorer.remote_path.clone());
                            explorer.remote_error = None;
                            explorer.pending_host_key = None;
                            explorer.remote_selected.clear();
                        }
                        Err(files::FileError::TrustRequired(key)) => {
                            explorer.pending_host_key = Some(key);
                            explorer.remote_entries.clear();
                            explorer.remote_error =
                                Some("This server has not been trusted yet.".into());
                        }
                        Err(error) => {
                            explorer.remote_error = Some(error.to_string());
                            explorer.remote_entries.clear();
                        }
                    }
                }
                ExplorerEvent::Transfer(profile_id, job_id, result) => {
                    let active_match = self
                        .explorer
                        .as_ref()
                        .is_some_and(|tab| tab.profile.id == profile_id);
                    let succeeded = result.is_ok();
                    if let Some(explorer) =
                        find_explorer_mut(&mut self.explorer, &mut self.explorer_tabs, &profile_id)
                    {
                        if let Some(job) =
                            explorer.transfers.iter_mut().find(|job| job.id == job_id)
                        {
                            job.state = match &result {
                                Ok(_) => TransferJobState::Done,
                                Err(message) if message.contains("cancelled") => {
                                    TransferJobState::Cancelled
                                }
                                Err(_) => TransferJobState::Failed,
                            };
                            job.message = Some(result.unwrap_or_else(|e| e));
                        }
                    }
                    if active_match && succeeded {
                        refresh_after_transfer = true;
                    }
                }
            }
        }
        if refresh_after_transfer {
            self.refresh_local_files();
            self.refresh_remote_files(None);
        }

        let mut activate: Option<usize> = None;
        let mut close: Option<usize> = None;
        let mut new_connection = false;
        egui::TopBottomPanel::top("topbar")
            .exact_height(46.0)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(app_color(8, 8, 8))
                    .inner_margin(egui::Margin::symmetric(12, 8)),
            )
            .show(ctx, |ui| {
                let drag_area = ui.max_rect();
                let drag_response = ui.interact(
                    drag_area,
                    ui.id().with("topbar-drag-area"),
                    egui::Sense::click_and_drag(),
                );
                if drag_response.drag_started() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if drag_response.double_clicked() {
                    let maximized = ui.input(|input| input.viewport().maximized.unwrap_or(false));
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                }
                ui.horizontal_centered(|ui| {
                    #[cfg(target_os = "macos")]
                    {
                        macos_window_controls(ui);
                        ui.add_space(8.0);
                    }
                    // ----- home button -----
                    let (home_rect, home_resp) =
                        ui.allocate_exact_size(Vec2::splat(30.0), egui::Sense::click());
                    if home_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        ui.painter().rect_filled(
                            home_rect,
                            egui::CornerRadius::same(6),
                            app_color(30, 31, 35),
                        );
                    }
                    let hc = home_rect.center();
                    let house_stroke = Stroke::new(1.6_f32, app_color(172, 176, 184));
                    ui.painter().line_segment(
                        [hc + Vec2::new(-6.0, 0.5), hc + Vec2::new(0.0, -5.0)],
                        house_stroke,
                    );
                    ui.painter().line_segment(
                        [hc + Vec2::new(0.0, -5.0), hc + Vec2::new(6.0, 0.5)],
                        house_stroke,
                    );
                    ui.painter().rect_stroke(
                        egui::Rect::from_min_max(
                            hc + Vec2::new(-4.0, 0.5),
                            hc + Vec2::new(4.0, 5.5),
                        ),
                        egui::CornerRadius::same(1),
                        house_stroke,
                        egui::StrokeKind::Inside,
                    );
                    let home_clicked = home_resp.clicked();
                    home_resp.on_hover_text("Home");
                    if home_clicked {
                        self.page = Page::Home;
                    }
                    ui.add_space(8.0);
                    // ----- search icon (opens the modal) -----
                    let (search_rect, search_resp) =
                        ui.allocate_exact_size(Vec2::splat(30.0), egui::Sense::click());
                    let search_hover = search_resp.hovered();
                    if search_hover {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        ui.painter().rect_filled(
                            search_rect,
                            egui::CornerRadius::same(6),
                            app_color(30, 31, 35),
                        );
                    }
                    let lens = search_rect.center() + Vec2::new(-1.5, -1.5);
                    let icon_stroke = Stroke::new(1.6_f32, app_color(172, 176, 184));
                    ui.painter().circle_stroke(lens, 4.5, icon_stroke);
                    ui.painter().line_segment(
                        [lens + Vec2::new(3.2, 3.2), lens + Vec2::new(6.2, 6.2)],
                        icon_stroke,
                    );
                    let search_clicked = search_resp.clicked();
                    search_resp.on_hover_text("Search tunnels (⌘K)");
                    if search_clicked {
                        self.open_search();
                    }
                    ui.add_space(12.0);
                    // ----- connection tabs (same row as the topbar) -----
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let tabs = self.connection_tabs.clone();
                        // Reserve room for the right-aligned controls
                        // (refresh, reveal-IPs, settings) so tabs can never
                        // crowd or overlap them.
                        let right_reserve = 150.0;
                        let plus_width = 28.0;
                        let spacing = 4.0;
                        let tabs_area = (ui.available_width() - right_reserve).max(0.0);
                        let count = tabs.len() as f32;
                        let budget = (tabs_area - plus_width - spacing * (count + 1.0)).max(0.0);
                        let desired: Vec<f32> = tabs
                            .iter()
                            .map(|tab| {
                                let text_width = ui.fonts(|fonts| {
                                    fonts
                                        .layout_no_wrap(
                                            tab.name.clone(),
                                            egui::FontId::monospace(12.0),
                                            Color32::WHITE,
                                        )
                                        .rect
                                        .size()
                                        .x
                                });
                                (text_width + 58.0).max(96.0)
                            })
                            .collect();
                        let widths = fit_tab_widths(&desired, budget, 52.0);
                        for (index, tab) in tabs.iter().enumerate() {
                            let is_live = connected(&self.status)
                                && self.status.server.as_ref().is_some_and(|active| {
                                    tab.profile_id.as_deref() == Some(active.id.as_str())
                                });
                            let active = self.active_connection == Some(index);
                            let width = widths[index];
                            let mut job = egui::text::LayoutJob::default();
                            job.wrap = egui::text::TextWrapping {
                                max_width: (width - 45.0).max(0.0),
                                max_rows: 1,
                                break_anywhere: true,
                                overflow_character: Some('…'),
                            };
                            job.append(
                                &tab.name,
                                0.0,
                                egui::TextFormat {
                                    font_id: egui::FontId::monospace(12.0),
                                    color: Color32::WHITE,
                                    ..Default::default()
                                },
                            );
                            let galley = ui.fonts(|fonts| fonts.layout_job(job));
                            let (rect, mut response) = ui
                                .allocate_exact_size(Vec2::new(width, 30.0), egui::Sense::click());
                            if galley.elided {
                                response = response.on_hover_text(tab.name.clone());
                            }
                            if response.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            let fill = if active {
                                app_color(21, 21, 21)
                            } else if response.hovered() {
                                app_color(14, 14, 14)
                            } else {
                                Color32::TRANSPARENT
                            };
                            ui.painter()
                                .rect_filled(rect, egui::CornerRadius::same(6), fill);
                            if active {
                                ui.painter().rect_stroke(
                                    rect,
                                    egui::CornerRadius::same(6),
                                    Stroke::new(1.0_f32, app_color(38, 38, 38)),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            let dot_color = if is_live {
                                app_color(78, 222, 163)
                            } else {
                                app_color(90, 90, 90)
                            };
                            ui.painter().circle_filled(
                                rect.left_center() + Vec2::new(13.0, 0.0),
                                3.0,
                                dot_color,
                            );
                            ui.painter().galley_with_override_text_color(
                                rect.left_center() + Vec2::new(22.0, -galley.rect.size().y / 2.0),
                                galley,
                                if active {
                                    app_color(237, 237, 237)
                                } else {
                                    app_color(160, 160, 160)
                                },
                            );
                            let close_rect = egui::Rect::from_center_size(
                                rect.right_center() - Vec2::new(13.0, 0.0),
                                Vec2::splat(16.0),
                            );
                            let close_response = ui.interact(
                                close_rect,
                                ui.id().with(("tab_close", index)),
                                egui::Sense::click(),
                            );
                            if close_response.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            let show_close =
                                active || response.hovered() || close_response.hovered();
                            if show_close {
                                let cross = Stroke::new(1.4_f32, app_color(160, 160, 160));
                                let c = close_rect.center();
                                ui.painter().line_segment(
                                    [c + Vec2::new(-3.5, -3.5), c + Vec2::new(3.5, 3.5)],
                                    cross,
                                );
                                ui.painter().line_segment(
                                    [c + Vec2::new(-3.5, 3.5), c + Vec2::new(3.5, -3.5)],
                                    cross,
                                );
                            }
                            if close_response.clicked() {
                                close = Some(index);
                            } else if response.clicked() && !active {
                                activate = Some(index);
                            }
                        }
                        ui.add_space(2.0);
                        let new_response = ui.add_sized(
                            Vec2::new(28.0, 30.0),
                            egui::Button::new(
                                RichText::new("+")
                                    .size(15.0)
                                    .color(app_color(160, 160, 160)),
                            )
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::NONE)
                            .corner_radius(6),
                        );
                        let new_clicked = new_response.clicked();
                        new_response.on_hover_text("New connection");
                        if new_clicked {
                            new_connection = true;
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_sized(Vec2::new(28.0, 24.0), egui::Button::new("↻"))
                            .on_hover_text("Refresh profiles and public IP")
                            .clicked()
                        {
                            self.refresh();
                            self.refresh_original_ip();
                        }
                        ui.add_space(8.0);
                        if Self::eye_button(ui, self.reveal_ips).clicked() {
                            self.reveal_ips = !self.reveal_ips;
                        }
                        ui.add_space(8.0);
                        if self.page != Page::Settings {
                            let settings_button = ui.add(
                                egui::Button::new(
                                    RichText::new("⚙")
                                        .size(14.0)
                                        .color(app_color(200, 200, 200)),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::NONE),
                            );
                            let settings_clicked = settings_button.clicked();
                            settings_button.on_hover_text("Settings");
                            if settings_clicked {
                                self.page = Page::Settings;
                            }
                        }
                    });
                });
            });

        if let Some(index) = close {
            self.close_connection(index);
        }
        if let Some(index) = activate {
            self.store_active_tab_page();
            self.active_connection = Some(index);
            self.message = None;
            self.restore_active_tab_page();
        }
        if new_connection {
            self.create_connection();
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(&ctx.style())
                    .fill(app_color(8, 8, 8))
                    .inner_margin(egui::Margin {
                        top: 4,
                        left: 12,
                        right: 12,
                        bottom: 12,
                    }),
            )
            .show(ctx, |ui| {
                if self.page == Page::Explorer {
                    // Full-bleed explorer: breadcrumb + split panes, no card.
                    egui::ScrollArea::vertical()
                        .auto_shrink([false; 2])
                        .show(ui, |ui| {
                            self.render_breadcrumb(ui);
                            ui.add_space(8.0);
                            if let Some(message) = self.message.clone() {
                                ui.label(
                                    RichText::new(mask_ip_text(&message, self.reveal_ips))
                                        .color(app_color(89, 214, 163)),
                                );
                                ui.add_space(10.0);
                            }
                            self.file_explorer_page(ui);
                        });
                } else {
                    // OpenCode-style main card: fills the panel. The surface
                    // (21,21,21) matches the active connection tab, so the selected
                    // tab reads as fused to the card beneath it. Breadcrumb is a
                    // fixed header section; the body scrolls inside.
                    let card_rect = ui.max_rect();
                    ui.painter().rect_filled(
                        card_rect,
                        egui::CornerRadius::same(12),
                        app_color(21, 21, 21),
                    );
                    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(card_rect), |ui| {
                        // Header section: breadcrumb + full-width divider.
                        egui::Frame::new()
                            .inner_margin(egui::Margin {
                                left: 16,
                                right: 16,
                                top: 10,
                                bottom: 8,
                            })
                            .show(ui, |ui| {
                                self.render_breadcrumb(ui);
                            });
                        let (sep_rect, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 1.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().hline(
                            sep_rect.x_range(),
                            sep_rect.min.y,
                            Stroke::new(1.0_f32, app_color(38, 38, 38)),
                        );
                        // Body section (scrolls within the remaining height).
                        egui::ScrollArea::vertical()
                            .auto_shrink([false; 2])
                            .show(ui, |ui| {
                                egui::Frame::new()
                                    .inner_margin(egui::Margin {
                                        left: 16,
                                        right: 16,
                                        top: 6,
                                        bottom: 16,
                                    })
                                    .show(ui, |ui| {
                                        if self.page != Page::Home {
                                            ui.label(
                                                RichText::new(page_description(self.page))
                                                    .color(app_color(160, 160, 160)),
                                            );
                                            ui.add_space(16.0);
                                        }
                                        if let Some(message) = self.message.clone() {
                                            ui.label(
                                                RichText::new(mask_ip_text(
                                                    &message,
                                                    self.reveal_ips,
                                                ))
                                                .color(app_color(89, 214, 163)),
                                            );
                                            ui.add_space(10.0);
                                        }
                                        match self.page {
                                            Page::Home => self.home(ui),
                                            Page::Servers => self.servers_page(ui),
                                            Page::Connection => self.connection_page(ui),
                                            Page::Settings => self.settings_page(ui),
                                            Page::Explorer => {}
                                        }
                                    });
                            });
                    });
                }
            });
        if let Some(server) = self.delete_target.clone() {
            let mut cancel = false;
            let mut confirm = false;
            let endpoint = format!(
                "{}@{}:{}",
                server.username,
                mask_ip_text(&server.hostname, self.reveal_ips),
                server.port
            );
            let modal_response = egui::Modal::new(egui::Id::new("delete-tunnel-modal"))
                .backdrop_color(Color32::from_black_alpha(150))
                .frame(modal_frame())
                .show(ctx, |ui| {
                    ui.set_width(430.0);
                    modal_header(
                        ui,
                        icon_trash,
                        "Delete tunnel?",
                        "This removes the saved profile from this device.",
                        soft_danger_bg(),
                        app_color(240, 110, 100),
                    );
                    ui.add_space(16.0);
                    dialog_info_card(ui, |ui| {
                        ui.label(
                            RichText::new(&server.name)
                                .monospace()
                                .size(12.5)
                                .strong()
                                .color(app_color(232, 232, 232)),
                        );
                        ui.add_space(2.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(endpoint)
                                    .monospace()
                                    .size(10.5)
                                    .color(app_color(150, 150, 150)),
                            )
                            .truncate(),
                        );
                    });
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(
                            "Connection settings and any saved credentials for this profile will be deleted. The remote server is not modified.",
                        )
                        .size(11.5)
                        .color(app_color(150, 150, 150)),
                    );
                    ui.add_space(16.0);
                    dialog_separator(ui);
                    ui.add_space(12.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if dialog_danger_button(ui, "Delete tunnel").clicked() {
                            confirm = true;
                        }
                        ui.add_space(8.0);
                        if dialog_cancel_button(ui, "Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if modal_response.should_close() {
                cancel = true;
            }
            if cancel {
                self.delete_target = None;
            }
            if confirm {
                if self
                    .status
                    .server
                    .as_ref()
                    .is_some_and(|active| active.id == server.id)
                    && connected(&self.status)
                {
                    let _ = self.runtime.block_on(async {
                        self.state.tunnel_manager.lock().await.disconnect().await
                    });
                }
                let result = self
                    .runtime
                    .block_on(profiles::delete_profile(&self.state.database, &server.id));
                self.connection_tabs.iter_mut().for_each(|connection| {
                    if connection.profile_id.as_deref() == Some(server.id.as_str()) {
                        connection.profile_id = None;
                    }
                });
                self.persist_connections();
                self.message = Some(
                    result
                        .map(|_| "Tunnel profile deleted.".to_owned())
                        .unwrap_or_else(|e| e.to_string()),
                );
                self.delete_target = None;
                self.refresh();
            }
        }
        if self.confirm_clear_logs {
            let mut cancel = false;
            let mut confirm = false;
            let log_count = self.state.logs.list().len();
            let modal_response = egui::Modal::new(egui::Id::new("clear-logs-modal"))
                .backdrop_color(Color32::from_black_alpha(150))
                .frame(modal_frame())
                .show(ctx, |ui| {
                    ui.set_width(420.0);
                    modal_header(
                        ui,
                        icon_trash,
                        "Clear session logs?",
                        "Remove all activity captured in this session.",
                        soft_danger_bg(),
                        app_color(240, 110, 100),
                    );
                    ui.add_space(16.0);
                    dialog_info_card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Session activity")
                                    .size(11.5)
                                    .color(app_color(150, 150, 150)),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(if log_count == 1 {
                                            "1 entry".to_owned()
                                        } else {
                                            format!("{log_count} entries")
                                        })
                                        .monospace()
                                        .size(11.0)
                                        .color(app_color(220, 220, 220)),
                                    );
                                },
                            );
                        });
                    });
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(
                            "Application and tunnel activity shown in this window will be cleared. New activity will still be recorded normally.",
                        )
                        .size(11.5)
                        .color(app_color(150, 150, 150)),
                    );
                    ui.add_space(16.0);
                    dialog_separator(ui);
                    ui.add_space(12.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if dialog_danger_button(ui, "Clear logs").clicked() {
                            confirm = true;
                        }
                        ui.add_space(8.0);
                        if dialog_cancel_button(ui, "Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if modal_response.should_close() {
                cancel = true;
            }
            if cancel {
                self.confirm_clear_logs = false;
            }
            if confirm {
                self.state.logs.clear();
                self.confirm_clear_logs = false;
            }
        }
        if self.about_open {
            egui::Window::new("About SSHPilot")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_width(320.0);
                    ui.horizontal(|ui| {
                        ui.image((self.logo.id(), Vec2::splat(40.0)));
                        ui.add_space(10.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new("SSHPilot")
                                    .size(18.0)
                                    .strong()
                                    .monospace()
                                    .color(app_color(237, 237, 237)),
                            );
                            ui.label(
                                RichText::new("v2.4.0-stable")
                                    .size(11.0)
                                    .monospace()
                                    .color(app_color(140, 140, 140)),
                            );
                        });
                    });
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("Connect · Tunnel · Develop\nNative SSH traffic routing for your machine.")
                            .size(12.0)
                            .color(app_color(160, 160, 160)),
                    );
                    ui.add_space(14.0);
                    ui.separator();
                    ui.add_space(10.0);
                    let active_theme = ThemeMode::from_setting(
                        self.settings
                            .get("theme")
                            .map(|value| value.as_str())
                            .unwrap_or("dark"),
                    );
                    let mut picked_theme = None;
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Theme")
                                .size(12.0)
                                .strong()
                                .color(app_color(237, 237, 237)),
                        );
                        ui.add_space(12.0);
                        egui::ComboBox::from_id_salt("about_theme_picker")
                            .selected_text(active_theme.label())
                            .width(150.0)
                            .show_ui(ui, |ui| {
                                for mode in ThemeMode::ALL {
                                    if ui
                                        .selectable_label(mode == active_theme, mode.label())
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        picked_theme = Some(mode);
                                    }
                                }
                            });
                    });
                    if let Some(mode) = picked_theme {
                        let ctx = ui.ctx().clone();
                        self.apply_theme(mode, &ctx);
                    }
                    ui.add_space(14.0);
                    ui.separator();
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button("Open Settings").clicked() {
                            self.about_open = false;
                            self.settings_section = 0;
                            self.page = Page::Settings;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Close").clicked() {
                                self.about_open = false;
                            }
                        });
                    });
                });
        }
        self.render_search_modal(ctx);
        self.store_active_tab_page();
    }
}

impl NativeApp {
    fn connection_existing_list(
        ui: &mut egui::Ui,
        available: &[ServerProfile],
        reveal: bool,
        add_existing: &mut Option<String>,
    ) {
        ui.label(
            RichText::new("EXISTING TUNNELS")
                .size(10.0)
                .strong()
                .color(app_color(140, 140, 140)),
        );
        ui.add_space(6.0);
        for profile in available {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(profile.name.clone())
                        .size(13.0)
                        .monospace()
                        .color(app_color(237, 237, 237)),
                );
                ui.label(
                    RichText::new(format!(
                        "{}@{}:{}",
                        profile.username,
                        mask_ip_text(&profile.hostname, reveal),
                        profile.port
                    ))
                    .size(11.0)
                    .monospace()
                    .color(app_color(140, 140, 140)),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("+ Add")
                                    .size(12.0)
                                    .color(app_color(78, 222, 163)),
                            )
                            .fill(app_color(26, 26, 26))
                            .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
                            .corner_radius(6),
                        )
                        .clicked()
                    {
                        *add_existing = Some(profile.id.clone());
                    }
                });
            });
        }
    }

    fn connection_page(&mut self, ui: &mut egui::Ui) {
        let Some(_index) = self.active_connection else {
            ui.label(
                RichText::new("No connection open. Use + above to create one.")
                    .size(13.0)
                    .color(app_color(160, 160, 160)),
            );
            return;
        };
        let mut add_tunnel = false;
        let mut add_existing: Option<String> = None;
        let mut connect_target: Option<String> = None;
        let mut disconnect_clicked = false;
        let mut switch_target: Option<String> = None;
        let mut edit_target: Option<ServerProfile> = None;
        let mut files_target: Option<ServerProfile> = None;

        if let Some(profile) = self.active_tab_profile() {
            let connected_now = connected(&self.status)
                && self
                    .status
                    .server
                    .as_ref()
                    .is_some_and(|active| active.id == profile.id);
            let busy = self.connection_busy;
            let home_location = self.home_location.clone();
            let server_location = self.server_location.clone();
            let geo_loading = self.geo_loading;
            let home_ip = self
                .status
                .original_public_ip
                .as_deref()
                .or(self.original_ip.as_deref())
                .unwrap_or(if self.original_ip_loading {
                    "Checking internet…"
                } else {
                    "Unavailable"
                });
            let proxy_ip = if connected_now {
                self.status
                    .public_ip
                    .as_deref()
                    .unwrap_or("Checking proxy IP…")
            } else {
                "Not connected"
            };
            let home_ip_display = mask_ip_text(home_ip, self.reveal_ips);
            let proxy_ip_display = mask_ip_text(proxy_ip, self.reveal_ips);
            let home_location_label =
                home_location
                    .as_ref()
                    .map(location_label)
                    .unwrap_or_else(|| {
                        if self.geo_loading {
                            "Finding approximate location…".into()
                        } else {
                            "Before proxy routing".into()
                        }
                    });
            let server_location_label = server_location
                .as_ref()
                .map(location_label)
                .unwrap_or_else(|| {
                    if connected_now && self.geo_loading {
                        "Locating SSH server…".into()
                    } else {
                        "Proxy exit address".into()
                    }
                });
            let uptime = uptime_label(self.status.connected_at.as_deref());
            let upload = format_transfer_bytes(self.status.upload_bytes);
            let download = format_transfer_bytes(self.status.download_bytes);
            let latency = self.status.latency_ms;
            let last_error = self.status.last_error.as_ref().map(|error| {
                mask_ip_text(
                    &format!(
                        "{} {}",
                        error.message,
                        error.details.as_deref().unwrap_or("")
                    ),
                    self.reveal_ips,
                )
            });
            egui::Frame::new()
                .fill(app_color(21, 21, 21))
                .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
                .corner_radius(10)
                .inner_margin(egui::Margin::same(24))
                .show(ui, |ui| {
                    ui.columns(2, |columns| {
                        let info = &mut columns[0];
                        info.add_space(2.0);
                        info.horizontal(|ui| {
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                            ui.painter().circle_filled(
                                rect.center(),
                                3.5,
                                if connected_now {
                                    app_color(78, 222, 163)
                                } else if busy {
                                    app_color(241, 190, 86)
                                } else {
                                    app_color(110, 110, 110)
                                },
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(if connected_now {
                                    "CONNECTED"
                                } else if busy {
                                    "CONNECTING"
                                } else {
                                    "DISCONNECTED"
                                })
                                .size(11.0)
                                .strong()
                                .color(if connected_now {
                                    app_color(78, 222, 163)
                                } else if busy {
                                    app_color(241, 190, 86)
                                } else {
                                    app_color(140, 140, 140)
                                }),
                            );
                            if connected_now {
                                if let Some(ms) = latency {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(format!("{ms} ms"))
                                                    .size(11.0)
                                                    .monospace()
                                                    .color(app_color(140, 140, 140)),
                                            );
                                        },
                                    );
                                }
                            }
                        });
                        info.add_space(12.0);
                        info.label(
                            RichText::new(profile.name.clone())
                                .size(22.0)
                                .monospace()
                                .strong()
                                .color(app_color(237, 237, 237)),
                        );
                        info.add_space(6.0);
                        info.label(
                            RichText::new(format!(
                                "{}@{}:{}",
                                profile.username,
                                mask_ip_text(&profile.hostname, self.reveal_ips),
                                profile.port
                            ))
                            .size(12.0)
                            .monospace()
                            .color(app_color(160, 160, 160)),
                        );
                        if connected_now {
                            info.add_space(14.0);
                            info.horizontal(|ui| {
                                ui.label(
                                    RichText::new("UPTIME")
                                        .size(10.0)
                                        .strong()
                                        .color(app_color(140, 140, 140)),
                                );
                                ui.label(
                                    RichText::new(uptime.as_deref().unwrap_or("—"))
                                        .size(11.0)
                                        .monospace()
                                        .color(app_color(237, 237, 237)),
                                );
                                ui.add_space(16.0);
                                ui.label(
                                    RichText::new("↑")
                                        .size(11.0)
                                        .monospace()
                                        .color(app_color(140, 140, 140)),
                                );
                                ui.label(
                                    RichText::new(upload)
                                        .size(11.0)
                                        .monospace()
                                        .color(app_color(237, 237, 237)),
                                );
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new("↓")
                                        .size(11.0)
                                        .monospace()
                                        .color(app_color(140, 140, 140)),
                                );
                                ui.label(
                                    RichText::new(download)
                                        .size(11.0)
                                        .monospace()
                                        .color(app_color(237, 237, 237)),
                                );
                            });
                        }
                        info.add_space(16.0);
                        info.horizontal(|ui| {
                            let action = if connected_now {
                                ui.add_enabled(
                                    !busy,
                                    egui::Button::new(
                                        RichText::new("Disconnect")
                                            .size(13.0)
                                            .strong()
                                            .color(app_color(245, 177, 92)),
                                    )
                                    .fill(app_color(26, 26, 26))
                                    .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
                                    .corner_radius(6),
                                )
                                .clicked()
                            } else {
                                ui.add_enabled(
                                    !busy,
                                    egui::Button::new(
                                        RichText::new(if busy {
                                            "Connecting…"
                                        } else {
                                            "Connect"
                                        })
                                        .size(13.0)
                                        .strong()
                                        .color(app_color(78, 222, 163)),
                                    )
                                    .fill(app_color(26, 26, 26))
                                    .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
                                    .corner_radius(6),
                                )
                                .clicked()
                            };
                            if action {
                                if connected_now {
                                    disconnect_clicked = true;
                                } else {
                                    connect_target = Some(profile.id.clone());
                                }
                            }
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Files")
                                            .size(13.0)
                                            .strong()
                                            .color(app_color(190, 190, 190)),
                                    )
                                    .fill(app_color(26, 26, 26))
                                    .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
                                    .corner_radius(6),
                                )
                                .on_hover_text("Open File Explorer")
                                .clicked()
                            {
                                files_target = Some(profile.clone());
                            }
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Edit")
                                            .size(13.0)
                                            .strong()
                                            .color(app_color(184, 198, 222)),
                                    )
                                    .fill(app_color(26, 26, 26))
                                    .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
                                    .corner_radius(6),
                                )
                                .on_hover_text("Edit tunnel")
                                .clicked()
                            {
                                edit_target = Some(profile.clone());
                            }
                            egui::ComboBox::from_id_salt("connection_change_tunnel")
                                .selected_text(format!("⇄  {}", profile.name))
                                .width(230.0)
                                .show_ui(ui, |ui| {
                                    for server in &self.servers {
                                        let current = server.id == profile.id;
                                        if ui
                                            .selectable_label(
                                                current,
                                                format!(
                                                    "{}  ·  {}:{}",
                                                    server.name,
                                                    mask_ip_text(&server.hostname, self.reveal_ips),
                                                    server.port
                                                ),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                            && !current
                                        {
                                            switch_target = Some(server.id.clone());
                                        }
                                    }
                                });
                        });
                        if let Some(error) = last_error.as_deref() {
                            info.add_space(10.0);
                            info.label(
                                RichText::new(error)
                                    .size(11.0)
                                    .monospace()
                                    .color(app_color(255, 140, 131)),
                            );
                        }
                        info.add_space(14.0);
                        info.separator();
                        info.add_space(10.0);
                        info.columns(2, |ip_columns| {
                            Self::home_ip_detail(
                                &mut ip_columns[0],
                                "YOUR PUBLIC IP",
                                &home_ip_display,
                                &home_location_label,
                            );
                            Self::home_ip_detail(
                                &mut ip_columns[1],
                                "PROXY EXIT IP",
                                &proxy_ip_display,
                                &server_location_label,
                            );
                        });
                        let map_ui = &mut columns[1];
                        map_ui.add_space(18.0);
                        let map_size = Vec2::new(map_ui.available_width(), 380.0);
                        self.paint_proxy_map(
                            map_ui,
                            map_size,
                            MapRouteContext {
                                home: home_location.as_ref(),
                                server: server_location.as_ref(),
                                loading: geo_loading,
                                connected: connected_now,
                                download_bytes: self.status.download_bytes,
                                upload_bytes: self.status.upload_bytes,
                            },
                        );
                    });
                });
        } else {
            let available: Vec<ServerProfile> = self.servers.clone();
            egui::Frame::new()
                .fill(app_color(21, 21, 21))
                .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
                .corner_radius(10)
                .inner_margin(egui::Margin::same(32))
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new("Choose a tunnel for this connection")
                                .size(16.0)
                                .monospace()
                                .strong()
                                .color(app_color(237, 237, 237)),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(
                                "Pick an existing tunnel or create a new one to start routing.",
                            )
                            .size(12.0)
                            .color(app_color(140, 140, 140)),
                        );
                        ui.add_space(16.0);
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("＋  Create a new tunnel")
                                        .size(13.0)
                                        .strong()
                                        .color(app_color(78, 222, 163)),
                                )
                                .fill(app_color(26, 26, 26))
                                .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
                                .corner_radius(6),
                            )
                            .clicked()
                        {
                            add_tunnel = true;
                        }
                        ui.add_space(12.0);
                    });
                    if available.is_empty() {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new("No saved tunnels yet — create one above.")
                                    .size(11.0)
                                    .monospace()
                                    .color(app_color(120, 120, 120)),
                            );
                        });
                    } else {
                        ui.add_space(10.0);
                        Self::connection_existing_list(
                            ui,
                            &available,
                            self.reveal_ips,
                            &mut add_existing,
                        );
                    }
                });
        }

        if let Some(profile_id) = add_existing {
            self.assign_profile_to_active_connection(&profile_id);
        }
        if add_tunnel {
            if let Some(connection) = self
                .connection_tabs
                .get(self.active_connection.unwrap_or(0))
            {
                self.pending_connection = Some(connection.id.clone());
            }
            self.editing = Some(empty_profile());
            self.page = Page::Servers;
        }
        if let Some(profile_id) = switch_target {
            self.assign_profile_to_active_connection(&profile_id);
        }
        if let Some(profile_id) = connect_target {
            self.selected = profile_id.clone();
            self.connect(&profile_id);
        }
        if disconnect_clicked {
            self.disconnect();
        }
        if let Some(profile) = edit_target {
            self.pending_connection = None;
            self.editing = Some(profile);
            self.page = Page::Servers;
        }
        if let Some(profile) = files_target {
            self.open_explorer(profile);
        }
    }

    fn home(&mut self, ui: &mut egui::Ui) {
        let connected_now = connected(&self.status);
        let home_location = self.home_location.clone();
        let server_location = self.server_location.clone();
        let home_ip = self
            .status
            .original_public_ip
            .as_deref()
            .or(self.original_ip.as_deref())
            .unwrap_or(if self.original_ip_loading {
                "Checking internet…"
            } else {
                "Unavailable"
            });
        let proxy_ip = if connected_now {
            self.status
                .public_ip
                .as_deref()
                .unwrap_or("Checking proxy IP…")
        } else {
            "Not connected"
        };
        let home_ip_display = mask_ip_text(home_ip, self.reveal_ips);
        let proxy_ip_display = mask_ip_text(proxy_ip, self.reveal_ips);
        let home_location_label = home_location
            .as_ref()
            .map(location_label)
            .unwrap_or_else(|| {
                if self.geo_loading {
                    "Finding approximate location…".into()
                } else {
                    "Before proxy routing".into()
                }
            });
        let server_location_label =
            server_location
                .as_ref()
                .map(location_label)
                .unwrap_or_else(|| {
                    if connected_now && self.geo_loading {
                        "Locating SSH server…".into()
                    } else {
                        "Proxy exit address".into()
                    }
                });
        let mut connect_clicked = false;
        let mut disconnect_clicked = false;
        let mut create_clicked = false;
        let mut files_clicked = false;
        let busy = self.connection_busy;
        let connected_server = self.status.server.clone();
        let files_profile = self
            .servers
            .iter()
            .find(|server| server.id == self.selected)
            .cloned()
            .or_else(|| {
                connected_server.as_ref().and_then(|active| {
                    self.servers
                        .iter()
                        .find(|server| server.id == active.id)
                        .cloned()
                })
            });
        let latency = self.status.latency_ms;
        let uptime = uptime_label(self.status.connected_at.as_deref());
        let upload = format_transfer_bytes(self.status.upload_bytes);
        let download = format_transfer_bytes(self.status.download_bytes);
        let last_error = self.status.last_error.as_ref().map(|error| {
            mask_ip_text(
                &format!(
                    "{} {}",
                    error.message,
                    error.details.as_deref().unwrap_or("")
                ),
                self.reveal_ips,
            )
        });
        egui::Frame::new()
            .fill(app_color(21, 21, 21))
            .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
            .corner_radius(10)
            .inner_margin(egui::Margin::same(24))
            .show(ui, |ui| {
                ui.columns(2, |columns| {
                    let info = &mut columns[0];
                    info.add_space(2.0);
                    info.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                        let dot = if connected_now {
                            app_color(78, 222, 163)
                        } else if busy {
                            app_color(241, 190, 86)
                        } else {
                            app_color(110, 110, 110)
                        };
                        ui.painter().circle_filled(rect.center(), 3.5, dot);
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(if connected_now {
                                "CONNECTED"
                            } else if busy {
                                "CONNECTING"
                            } else {
                                "DISCONNECTED"
                            })
                            .size(11.0)
                            .strong()
                            .color(dot),
                        );
                        if connected_now {
                            if let Some(ms) = latency {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            RichText::new(format!("{ms} ms"))
                                                .size(11.0)
                                                .monospace()
                                                .color(app_color(140, 140, 140)),
                                        );
                                    },
                                );
                            }
                        }
                    });
                    info.add_space(12.0);
                    info.label(
                        RichText::new(if connected_now {
                            "SSH proxy connected"
                        } else {
                            "SSH proxy connection"
                        })
                        .size(22.0)
                        .monospace()
                        .strong()
                        .color(app_color(237, 237, 237)),
                    );
                    info.add_space(6.0);
                    if connected_now {
                        if let Some(server) = connected_server.as_ref() {
                            info.label(
                                RichText::new(format!(
                                    "{}  ·  {}@{}:{}",
                                    server.name,
                                    server.username,
                                    mask_ip_text(&server.hostname, self.reveal_ips),
                                    server.port
                                ))
                                .size(12.0)
                                .monospace()
                                .color(app_color(160, 160, 160)),
                            );
                        }
                        info.add_space(14.0);
                        info.horizontal(|ui| {
                            ui.label(
                                RichText::new("UPTIME")
                                    .size(10.0)
                                    .strong()
                                    .color(app_color(140, 140, 140)),
                            );
                            ui.label(
                                RichText::new(uptime.as_deref().unwrap_or("—"))
                                    .size(11.0)
                                    .monospace()
                                    .color(app_color(237, 237, 237)),
                            );
                            ui.add_space(16.0);
                            ui.label(
                                RichText::new("↑")
                                    .size(11.0)
                                    .monospace()
                                    .color(app_color(140, 140, 140)),
                            );
                            ui.label(
                                RichText::new(upload)
                                    .size(11.0)
                                    .monospace()
                                    .color(app_color(237, 237, 237)),
                            );
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("↓")
                                    .size(11.0)
                                    .monospace()
                                    .color(app_color(140, 140, 140)),
                            );
                            ui.label(
                                RichText::new(download)
                                    .size(11.0)
                                    .monospace()
                                    .color(app_color(237, 237, 237)),
                            );
                        });
                    } else {
                        info.label(
                            RichText::new("Route local traffic through an SSH server.")
                                .size(13.0)
                                .color(app_color(140, 140, 140)),
                        );
                    }
                    info.add_space(18.0);
                    if self.servers.is_empty() {
                        create_clicked = info
                            .add(
                                egui::Button::new(
                                    RichText::new("＋  Create a tunnel profile")
                                        .size(13.0)
                                        .color(app_color(237, 237, 237)),
                                )
                                .fill(app_color(26, 26, 26))
                                .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
                                .corner_radius(6),
                            )
                            .clicked();
                    } else {
                        info.label(
                            RichText::new("TUNNEL PROFILE")
                                .size(10.0)
                                .strong()
                                .color(app_color(140, 140, 140)),
                        );
                        info.add_space(5.0);
                        // Profile picker and the connect/disconnect action share
                        // one row: the combo takes the slack, the button keeps a
                        // reserved slot on the right.
                        info.horizontal(|ui| {
                            let button_reserve = 176.0;
                            egui::ComboBox::from_id_salt("home_tunnel_profile")
                                .selected_text(
                                    self.servers
                                        .iter()
                                        .find(|server| server.id == self.selected)
                                        .map(|server| server.name.as_str())
                                        .unwrap_or("Select a profile"),
                                )
                                .width((ui.available_width() - button_reserve).max(120.0))
                                // Taller dropdown; the profile list scrolls inside
                                // while the "New tunnel" action stays pinned below it.
                                .height(440.0)
                                .show_ui(ui, |ui| {
                                    egui::ScrollArea::vertical()
                                        .id_salt("home_tunnel_profile_list")
                                        .max_height(380.0)
                                        .auto_shrink([false, true])
                                        .show(ui, |ui| {
                                            for server in &self.servers {
                                                ui.selectable_value(
                                                    &mut self.selected,
                                                    server.id.clone(),
                                                    format!(
                                                        "{}  ·  {}:{}",
                                                        server.name,
                                                        mask_ip_text(
                                                            &server.hostname,
                                                            self.reveal_ips
                                                        ),
                                                        server.port
                                                    ),
                                                )
                                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                                            }
                                        });
                                    ui.separator();
                                    if ui
                                        .selectable_label(
                                            false,
                                            RichText::new("＋  New tunnel")
                                                .size(12.0)
                                                .color(app_color(237, 237, 237)),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        create_clicked = true;
                                    }
                                });
                            ui.add_space(8.0);
                            let action = if connected_now {
                                ui.add_enabled(
                                    !busy,
                                    egui::Button::new(
                                        RichText::new("Disconnect")
                                            .size(13.0)
                                            .strong()
                                            .color(app_color(245, 177, 92)),
                                    )
                                    .fill(app_color(26, 26, 26))
                                    .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
                                    .corner_radius(6),
                                )
                                .clicked()
                            } else {
                                ui.add_enabled(
                                    !busy,
                                    egui::Button::new(
                                        RichText::new(if busy {
                                            "Connecting…"
                                        } else {
                                            "Connect"
                                        })
                                        .size(13.0)
                                        .strong()
                                        .color(app_color(78, 222, 163)),
                                    )
                                    .fill(app_color(26, 26, 26))
                                    .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
                                    .corner_radius(6),
                                )
                                .clicked()
                            };
                            connect_clicked = action && !connected_now;
                            disconnect_clicked = action && connected_now;
                            ui.add_space(8.0);
                            if ui
                                .add_enabled(
                                    files_profile.is_some(),
                                    egui::Button::new(
                                        RichText::new("Files")
                                            .size(13.0)
                                            .strong()
                                            .color(app_color(190, 190, 190)),
                                    )
                                    .fill(app_color(26, 26, 26))
                                    .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
                                    .corner_radius(6),
                                )
                                .on_hover_text("Open File Explorer")
                                .clicked()
                            {
                                files_clicked = true;
                            }
                        });
                    }
                    if let Some(error) = last_error.as_deref() {
                        info.add_space(10.0);
                        info.label(
                            RichText::new(error)
                                .size(11.0)
                                .monospace()
                                .color(app_color(255, 140, 131)),
                        );
                    }
                    info.add_space(14.0);
                    info.separator();
                    info.add_space(10.0);
                    info.columns(2, |ip_columns| {
                        Self::home_ip_detail(
                            &mut ip_columns[0],
                            "YOUR PUBLIC IP",
                            &home_ip_display,
                            &home_location_label,
                        );
                        Self::home_ip_detail(
                            &mut ip_columns[1],
                            "PROXY EXIT IP",
                            &proxy_ip_display,
                            &server_location_label,
                        );
                    });

                    let map_ui = &mut columns[1];
                    map_ui.add_space(18.0);
                    let map_size = Vec2::new(map_ui.available_width(), 320.0);
                    self.paint_proxy_map(
                        map_ui,
                        map_size,
                        MapRouteContext {
                            home: home_location.as_ref(),
                            server: server_location.as_ref(),
                            loading: self.geo_loading,
                            connected: connected_now,
                            download_bytes: self.status.download_bytes,
                            upload_bytes: self.status.upload_bytes,
                        },
                    );
                });
            });

        if create_clicked {
            self.pending_connection = None;
            self.editing = Some(empty_profile());
            self.page = Page::Servers;
        } else if disconnect_clicked {
            self.disconnect();
        } else if connect_clicked {
            let id = self.selected.clone();
            self.assign_profile_to_active_connection(&id);
            self.connect(&id);
        }
        if files_clicked {
            if let Some(profile) = files_profile {
                self.open_explorer(profile);
            }
        }

        ui.add_space(14.0);
        Self::panel(ui, "Recent activity", |ui| {
            self.show_logs(ui, 5);
        });
    }

    fn home_ip_detail(ui: &mut egui::Ui, title: &str, value: &str, note: &str) {
        ui.label(
            RichText::new(title)
                .size(10.0)
                .strong()
                .color(app_color(140, 140, 140)),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(value)
                .size(13.0)
                .monospace()
                .strong()
                .color(app_color(237, 237, 237)),
        );
        ui.label(
            RichText::new(note)
                .size(10.0)
                .color(app_color(120, 120, 120)),
        );
    }

    fn servers_page(&mut self, ui: &mut egui::Ui) {
        if let Some(mut profile) = self.editing.take() {
            let mut form_done = false;
            let is_editing = self.servers.iter().any(|saved| saved.id == profile.id);
            let mut port_text = self
                .editing_port_text
                .as_ref()
                .filter(|(profile_id, _)| profile_id == &profile.id)
                .map(|(_, text)| text.clone())
                .unwrap_or_else(|| profile.port.to_string());
            let mut port_is_valid = true;
            let mut tags = profile.tags.join(", ");
            let mut step = self
                .wizard_state
                .as_ref()
                .filter(|(id, _)| *id == profile.id)
                .map(|(_, step)| *step)
                .unwrap_or(0)
                .min(2);
            let mut next_step = false;
            let mut prev_step = false;
            let wizard_steps = ["Connection", "Authentication", "Routing & review"];
            Self::panel(
                ui,
                if is_editing {
                    "Edit SSH Tunnel"
                } else {
                    "New SSH Tunnel"
                },
                |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for (index, label) in wizard_steps.iter().enumerate() {
                            if index > 0 {
                                ui.label(
                                    RichText::new("—").size(11.0).color(app_color(90, 90, 90)),
                                );
                            }
                            let (circle, number_color, text_color) = if index < step {
                                (
                                    app_color(78, 222, 163),
                                    app_color(10, 30, 22),
                                    app_color(237, 237, 237),
                                )
                            } else if index == step {
                                (
                                    app_color(237, 237, 237),
                                    app_color(10, 10, 10),
                                    app_color(237, 237, 237),
                                )
                            } else {
                                (
                                    app_color(38, 38, 38),
                                    app_color(140, 140, 140),
                                    app_color(120, 120, 120),
                                )
                            };
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::hover());
                            ui.painter().circle_filled(rect.center(), 9.0, circle);
                            let number_text = if index < step {
                                "✓".to_owned()
                            } else {
                                (index + 1).to_string()
                            };
                            ui.painter().text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                &number_text,
                                egui::FontId::monospace(10.0),
                                number_color,
                            );
                            ui.label(RichText::new(*label).size(12.0).strong().color(text_color));
                        }
                    });
                    ui.add_space(14.0);
                    if step == 0 {
                        ui.label(
                            RichText::new("Connection details")
                                .size(14.0)
                                .strong()
                                .color(app_color(205, 205, 205)),
                        );
                        ui.add_space(6.0);
                        let name_width = ui.available_width();
                        form_text_field(
                            ui,
                            "Tunnel name",
                            &mut profile.name,
                            name_width,
                            "Ubuntu Server",
                            false,
                        );
                        ui.add_space(10.0);
                        let row_width = ui.available_width();
                        let field_width = (row_width - 16.0).max(300.0);
                        let username_width = field_width * 0.4;
                        let port_width = 112.0;
                        let host_width = (field_width - username_width - port_width).max(120.0);
                        let mask_host = !self.reveal_ips
                            && profile.hostname.parse::<std::net::IpAddr>().is_ok();
                        ui.horizontal(|fields| {
                            form_text_field(
                                fields,
                                "SSH username",
                                &mut profile.username,
                                username_width,
                                "root",
                                false,
                            );
                            form_text_field(
                                fields,
                                "Host address",
                                &mut profile.hostname,
                                host_width,
                                "203.0.113.42",
                                mask_host,
                            );
                            form_text_field(
                                fields,
                                "Port",
                                &mut port_text,
                                port_width,
                                "22",
                                false,
                            );
                        });
                        port_is_valid = port_text.parse::<u16>().is_ok_and(|port| port > 0);
                        if let Ok(port) = port_text.parse::<u16>() {
                            profile.port = port;
                        }
                        if !port_is_valid {
                            ui.label(
                                RichText::new("Port must be between 1 and 65535.")
                                    .size(11.0)
                                    .color(app_color(255, 180, 171)),
                            );
                        }
                        ui.add_space(12.0);
                        form_text_field(
                            ui,
                            "Tags (optional)",
                            &mut tags,
                            ui.available_width(),
                            "production, staging, uat",
                            false,
                        );
                        profile.tags = tags
                            .split(',')
                            .map(str::trim)
                            .filter(|tag| !tag.is_empty())
                            .map(str::to_owned)
                            .collect();
                        if !(profile.name.trim().is_empty()
                            || profile.username.trim().is_empty()
                            || profile.hostname.trim().is_empty())
                            && !port_is_valid
                        {
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Fix the highlighted fields to continue.")
                                    .size(11.0)
                                    .color(app_color(140, 140, 140)),
                            );
                        }
                    }
                    if step == 1 {
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new("Authentication")
                                .size(14.0)
                                .strong()
                                .color(app_color(205, 205, 205)),
                        );
                        ui.add_space(6.0);
                        ui.columns(2, |columns| {
                            form_choice_card(
                                &mut columns[0],
                                &mut profile.auth_method,
                                AuthMethod::SshAgent,
                                "System SSH / Agent",
                                "Use the local SSH agent or platform key store.",
                            );
                            form_choice_card(
                                &mut columns[1],
                                &mut profile.auth_method,
                                AuthMethod::PrivateKey,
                                "Custom Private Key",
                                "Choose a key file for this tunnel profile.",
                            );
                        });
                        if matches!(profile.auth_method, AuthMethod::PrivateKey) {
                            ui.add_space(8.0);
                            let mut key = profile.private_key_path.clone().unwrap_or_default();
                            ui.horizontal(|ui| {
                                form_text_field(
                                    ui,
                                    "Private key path",
                                    &mut key,
                                    (ui.available_width() - 100.0).max(180.0),
                                    "~/.ssh/id_ed25519",
                                    false,
                                );
                                ui.add_space(8.0);
                                if ui.button("Browse…").clicked() {
                                    if let Some(path) = rfd::FileDialog::new().pick_file() {
                                        key = path.to_string_lossy().to_string();
                                    }
                                }
                            });
                            profile.private_key_path =
                                (!key.trim().is_empty()).then(|| key.trim().to_owned());
                        }
                    }
                    if step == 2 {
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new("Routing mode")
                                .size(14.0)
                                .strong()
                                .color(app_color(205, 205, 205)),
                        );
                        ui.add_space(6.0);
                        ui.columns(2, |columns| {
                            for (index, (mode, label, description)) in [
                                (
                                    RoutingMode::All,
                                    "Route all traffic",
                                    "Send internet traffic through this tunnel.",
                                ),
                                (
                                    RoutingMode::SelectedIps,
                                    "Selected IPs",
                                    "Route explicit IP addresses only.",
                                ),
                                (
                                    RoutingMode::SelectedSubnets,
                                    "Selected subnets",
                                    "Route CIDR networks through the tunnel.",
                                ),
                                (
                                    RoutingMode::SelectedDomains,
                                    "Selected domains",
                                    "Route traffic for chosen domain names.",
                                ),
                                (
                                    RoutingMode::Hybrid,
                                    "Hybrid",
                                    "Combine IPs, subnets, domains, and exclusions.",
                                ),
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                form_choice_card(
                                    &mut columns[index % 2],
                                    &mut profile.routing_mode,
                                    mode,
                                    label,
                                    description,
                                );
                            }
                        });
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut profile.dns_enabled, "Remote DNS")
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            ui.add_space(16.0);
                            ui.checkbox(&mut profile.auto_reconnect, "Reconnect automatically")
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                        });
                        ui.add_space(16.0);
                        ui.label(
                            RichText::new("Review")
                                .size(10.0)
                                .strong()
                                .color(app_color(140, 140, 140)),
                        );
                        ui.add_space(6.0);
                        let routing_label = match profile.routing_mode {
                            RoutingMode::All => "Route all traffic",
                            RoutingMode::SelectedIps => "Selected IPs",
                            RoutingMode::SelectedSubnets => "Selected subnets",
                            RoutingMode::SelectedDomains => "Selected domains",
                            RoutingMode::Hybrid => "Hybrid",
                        };
                        let auth_label = match profile.auth_method {
                            AuthMethod::SshAgent => "System SSH / Agent",
                            AuthMethod::PrivateKey => profile
                                .private_key_path
                                .as_deref()
                                .unwrap_or("Private key (not selected)"),
                        };
                        egui::Frame::new()
                            .fill(app_color(14, 14, 14))
                            .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
                            .corner_radius(8)
                            .inner_margin(egui::Margin::symmetric(14, 10))
                            .show(ui, |ui| {
                                for (label, value) in [
                                    ("Name", profile.name.clone()),
                                    (
                                        "Endpoint",
                                        format!(
                                            "{}@{}:{}",
                                            profile.username, profile.hostname, profile.port
                                        ),
                                    ),
                                    ("Authentication", auth_label.to_owned()),
                                    ("Routing", routing_label.to_owned()),
                                ] {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(label)
                                                .size(11.0)
                                                .monospace()
                                                .color(app_color(140, 140, 140)),
                                        );
                                        ui.add_space(12.0);
                                        ui.label(
                                            RichText::new(mask_ip_text(&value, self.reveal_ips))
                                                .size(12.0)
                                                .monospace()
                                                .color(app_color(237, 237, 237)),
                                        );
                                    });
                                }
                            });
                    }

                    if let Some(result) = self.diagnostic.as_deref() {
                        let failed = result.to_ascii_lowercase().contains("fail")
                            || result.to_ascii_lowercase().contains("error");
                        let feedback_color = if failed {
                            app_color(255, 180, 171)
                        } else {
                            app_color(78, 222, 163)
                        };
                        ui.add_space(8.0);
                        egui::Frame::new()
                            .fill(if failed {
                                app_color(62, 29, 34)
                            } else {
                                app_color(19, 45, 42)
                            })
                            .corner_radius(7)
                            .inner_margin(egui::Margin::symmetric(10, 7))
                            .show(ui, |feedback| {
                                feedback.label(
                                    RichText::new(mask_ip_text(result, self.reveal_ips))
                                        .color(feedback_color),
                                );
                            });
                    }

                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(8.0);
                    let nav_valid = !profile.name.trim().is_empty()
                        && !profile.username.trim().is_empty()
                        && !profile.hostname.trim().is_empty()
                        && port_is_valid;
                    ui.horizontal(|ui| {
                        if step > 0 && ui.button("← Back").clicked() {
                            prev_step = true;
                        }
                        if ui.button("Cancel").clicked() {
                            self.editing = None;
                            self.pending_connection = None;
                            form_done = true;
                        }
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |actions| {
                                if step < 2 {
                                    let next = Self::primary_button(actions, "Next");
                                    if (step != 0 || nav_valid) && next.clicked() {
                                        next_step = true;
                                    }
                                } else if Self::primary_button(actions, "Save Tunnel").clicked() {
                                    if !port_is_valid {
                                        self.message =
                                            Some("Port must be between 1 and 65535.".into());
                                    } else {
                                        self.editing = Some(profile.clone());
                                        self.save_server();
                                        form_done = self.editing.is_none();
                                    }
                                }
                                if actions.button("Test Connection").clicked() {
                                    let candidate = profile.clone();
                                    let sender = self.diagnostic_sender.clone();
                                    self.diagnostic = Some("Testing SSH connection…".into());
                                    self.runtime.spawn(async move {
                                        let result =
                                            ssh::client::OpenSshClient::test(&candidate).await;
                                        let text = result
                                            .map(|r| r.message)
                                            .unwrap_or_else(|e| e.to_string());
                                        let _ = sender.send(text);
                                    });
                                }
                            },
                        );
                    });
                },
            );
            if next_step && step < 2 {
                step += 1;
            }
            if prev_step && step > 0 {
                step -= 1;
            }
            if !form_done {
                self.editing_port_text = Some((profile.id.clone(), port_text));
                self.wizard_state = Some((profile.id.clone(), step));
                self.editing = Some(profile);
            } else {
                self.editing_port_text = None;
                self.wizard_state = None;
            }
            return;
        }
        Self::panel(ui, "Saved SSH Tunnels", |ui| {
            if self.servers.is_empty() {
                ui.label("No SSH tunnels configured. Add a profile to get started.");
                return;
            }
            let query = self.query.trim().to_lowercase();
            let search_terms = query.split_whitespace().collect::<Vec<_>>();
            let profiles = self
                .servers
                .iter()
                .filter(|profile| {
                    if search_terms.is_empty() {
                        return true;
                    }
                    let searchable = format!(
                        "{} {} {} {}",
                        profile.name,
                        profile.hostname,
                        profile.username,
                        profile.tags.join(" ")
                    )
                    .to_lowercase();
                    search_terms.iter().all(|term| searchable.contains(term))
                })
                .cloned()
                .collect::<Vec<_>>();
            if profiles.is_empty() {
                ui.label(if query.is_empty() {
                    "No SSH tunnels configured. Add a profile to get started."
                } else {
                    "No SSH profiles match this search."
                });
            }
            for profile in profiles {
                let is_connected = self
                    .status
                    .server
                    .as_ref()
                    .is_some_and(|active| active.id == profile.id && connected(&self.status));
                egui::Frame::new()
                    .fill(if is_connected {
                        app_color(19, 45, 42)
                    } else {
                        app_color(35, 35, 35)
                    })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if is_connected {
                            app_color(0, 165, 114)
                        } else {
                            app_color(82, 82, 82)
                        },
                    ))
                    .corner_radius(9)
                    .inner_margin(egui::Margin::symmetric(12, 9))
                    .show(ui, |row| {
                        row.horizontal(|row| {
                            row.vertical(|details| {
                                details.label(
                                    RichText::new(&profile.name)
                                        .size(14.0)
                                        .strong()
                                        .color(app_color(220, 220, 220)),
                                );
                                details.label(
                                    RichText::new(format!(
                                        "{}@{}:{}",
                                        profile.username,
                                        mask_ip_text(&profile.hostname, self.reveal_ips),
                                        profile.port
                                    ))
                                    .size(11.0)
                                    .monospace()
                                    .color(app_color(160, 160, 160)),
                                );
                                if !profile.tags.is_empty() {
                                    details.label(
                                        RichText::new(profile.tags.join("  ·  "))
                                            .size(10.0)
                                            .color(app_color(205, 205, 205)),
                                    );
                                }
                            });
                            row.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |actions| {
                                    if tunnel_action_button(
                                        actions,
                                        TunnelAction::Delete,
                                        app_color(235, 109, 119),
                                        true,
                                    )
                                    .on_hover_text("Delete tunnel")
                                    .clicked()
                                    {
                                        self.delete_target = Some(profile.clone());
                                    }
                                    if is_connected {
                                        if tunnel_action_button(
                                            actions,
                                            TunnelAction::Disconnect,
                                            app_color(245, 177, 92),
                                            !self.connection_busy,
                                        )
                                        .on_hover_text("Disconnect")
                                        .clicked()
                                            && !self.connection_busy
                                        {
                                            let manager = self.state.tunnel_manager.clone();
                                            let sender = self.connection_sender.clone();
                                            self.connection_busy = true;
                                            self.runtime.spawn(async move {
                                                let result = manager
                                                    .lock()
                                                    .await
                                                    .disconnect()
                                                    .await
                                                    .map_err(|error| error.to_string());
                                                let _ = sender.send(result);
                                            });
                                        }
                                    } else if tunnel_action_button(
                                        actions,
                                        TunnelAction::Connect,
                                        app_color(78, 222, 163),
                                        !self.connection_busy,
                                    )
                                    .on_hover_text("Connect")
                                    .clicked()
                                    {
                                        self.connect(&profile.id);
                                    }
                                    if tunnel_action_button(
                                        actions,
                                        TunnelAction::Test,
                                        app_color(190, 190, 190),
                                        true,
                                    )
                                    .on_hover_text("Test connection")
                                    .clicked()
                                    {
                                        let candidate = profile.clone();
                                        let sender = self.diagnostic_sender.clone();
                                        self.diagnostic = Some("Testing SSH connection…".into());
                                        self.runtime.spawn(async move {
                                            let result =
                                                ssh::client::OpenSshClient::test(&candidate).await;
                                            let message = result
                                                .map(|result| result.message)
                                                .unwrap_or_else(|error| error.to_string());
                                            let _ = sender.send(message);
                                        });
                                    }
                                    if tunnel_action_button(
                                        actions,
                                        TunnelAction::Edit,
                                        app_color(184, 198, 222),
                                        true,
                                    )
                                    .on_hover_text("Edit tunnel")
                                    .clicked()
                                    {
                                        self.editing = Some(profile.clone());
                                    }
                                    if tunnel_action_button(
                                        actions,
                                        TunnelAction::Files,
                                        app_color(175, 175, 175),
                                        true,
                                    )
                                    .on_hover_text("Open File Explorer")
                                    .clicked()
                                    {
                                        self.open_explorer(profile.clone());
                                    }
                                    actions.add_space(8.0);
                                    if is_connected {
                                        let light_mode = LIGHT_THEME.load(Ordering::Relaxed);
                                        let (badge_bg, badge_fg) = if light_mode {
                                            (
                                                Color32::from_rgb(209, 250, 229),
                                                Color32::from_rgb(6, 78, 59),
                                            )
                                        } else {
                                            (
                                                Color32::from_rgb(78, 222, 163),
                                                Color32::from_rgb(0, 56, 36),
                                            )
                                        };
                                        egui::Frame::new()
                                            .fill(badge_bg)
                                            .corner_radius(99)
                                            .inner_margin(egui::Margin::symmetric(8, 4))
                                            .show(actions, |badge| {
                                                badge.label(
                                                    RichText::new("CONNECTED")
                                                        .size(9.0)
                                                        .monospace()
                                                        .strong()
                                                        .color(badge_fg),
                                                );
                                            });
                                    }
                                },
                            );
                        });
                    });
                ui.add_space(7.0);
            }
        });
    }
    /// OpenCode-style breadcrumb: app glyph + `SSHPilot / Page`. Rendered as the
    /// header section of the main card. Clicking `SSHPilot` returns home; on the
    /// Servers page the tunnel-list crumb is clickable and an editor crumb
    /// ("New Tunnel" / "Edit Tunnel") appends when composing.
    fn render_breadcrumb(&mut self, ui: &mut egui::Ui) {
        let editor_crumb = self.editing.as_ref().map(|profile| {
            if self.servers.iter().any(|saved| saved.id == profile.id) {
                "Edit Tunnel"
            } else {
                "New Tunnel"
            }
        });
        let page = self.page;
        let title = page_title(page).to_owned();
        ui.horizontal(|ui| {
            ui.add_space(2.0);
            ui.image((self.logo.id(), Vec2::splat(15.0)));
            ui.add_space(6.0);
            let home = ui.add(
                egui::Button::new(
                    RichText::new("SSHPilot")
                        .size(11.5)
                        .color(app_color(168, 168, 168)),
                )
                .frame(false),
            );
            if home
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                self.page = Page::Home;
                self.message = None;
            }
            if page != Page::Home {
                ui.label(
                    RichText::new("/")
                        .size(11.0)
                        .color(app_color(110, 110, 110)),
                );
                if page == Page::Servers {
                    let tunnels = ui.add(
                        egui::Button::new(
                            RichText::new(title.clone())
                                .size(11.5)
                                .color(app_color(214, 214, 214)),
                        )
                        .frame(false),
                    );
                    if tunnels
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Back to the SSH tunnel list")
                        .clicked()
                    {
                        self.editing = None;
                        self.message = None;
                    }
                    if let Some(label) = editor_crumb {
                        ui.label(
                            RichText::new("/")
                                .size(11.0)
                                .color(app_color(110, 110, 110)),
                        );
                        ui.label(
                            RichText::new(label)
                                .size(11.5)
                                .color(app_color(237, 237, 237)),
                        );
                    }
                } else {
                    ui.label(
                        RichText::new(title)
                            .size(11.5)
                            .color(app_color(237, 237, 237)),
                    );
                }
            }
        });
    }

    fn file_explorer_page(&mut self, ui: &mut egui::Ui) {
        let mut activate_tab = None;
        let mut go_back = false;
        let mut local_shortcut = None;
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let pinned = [
            ("Desktop", home.join("Desktop")),
            ("Downloads", home.join("Downloads")),
            ("Documents", home.join("Documents")),
            ("Pictures", home.join("Pictures")),
        ];
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if ui
                .small_button("←")
                .on_hover_text("Back to connection")
                .clicked()
            {
                go_back = true;
            }
            let current_name = self
                .explorer
                .as_ref()
                .map(|explorer| explorer.profile.name.clone())
                .unwrap_or_else(|| "No explorer open".into());
            egui::ComboBox::from_id_salt("explorer_tab_picker")
                .selected_text(format!("◫  {current_name}"))
                .width(230.0)
                .show_ui(ui, |ui| {
                    for index in 0..=self.explorer_tabs.len() {
                        let tab = if index == 0 {
                            self.explorer.as_ref()
                        } else {
                            self.explorer_tabs.get(index - 1)
                        };
                        let Some(tab) = tab else { continue };
                        if ui
                            .selectable_label(index == 0, tab.profile.name.clone())
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                            && index > 0
                        {
                            activate_tab = Some(index - 1);
                        }
                    }
                });
            let pinned_menu = egui::menu::menu_custom_button(
                ui,
                egui::Button::new("")
                    .frame(false)
                    .min_size(Vec2::new(28.0, 24.0)),
                |ui| {
                    if ui
                        .selectable_label(false, "⌂  Home")
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        local_shortcut = Some(home.clone());
                        ui.close_menu();
                    }
                    for (label, path) in &pinned {
                        if ui
                            .selectable_label(false, format!("▰  {label}"))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            local_shortcut = Some(path.clone());
                            ui.close_menu();
                        }
                    }
                },
            );
            let pinned_open = pinned_menu.inner.is_some();
            let pinned_response = pinned_menu
                .response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Pinned folders");
            if pinned_response.hovered() || pinned_open {
                ui.painter().rect_filled(
                    pinned_response.rect.shrink(2.0),
                    egui::CornerRadius::same(4),
                    app_color(33, 33, 33),
                );
            }
            icon_pin(
                ui.painter(),
                pinned_response.rect.center(),
                if pinned_response.hovered() || pinned_open {
                    app_color(244, 244, 244)
                } else {
                    app_color(158, 158, 158)
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(explorer) = self.explorer.as_ref() {
                    ui.label(
                        RichText::new(format!(
                            "{} · {}@{}:{}",
                            explorer.profile.name,
                            explorer.profile.username,
                            mask_ip_text(&explorer.profile.hostname, self.reveal_ips),
                            explorer.profile.port
                        ))
                        .monospace()
                        .size(11.0)
                        .color(app_color(140, 140, 140)),
                    );
                }
            });
        });
        ui.add_space(10.0);
        ui.vertical(|ui| self.file_explorer_content(ui));
        if let Some(index) = activate_tab {
            if let Some(tab) = self.explorer_tabs.get_mut(index) {
                if let Some(current) = self.explorer.as_mut() {
                    std::mem::swap(current, tab);
                }
            }
            self.refresh_local_files();
            self.refresh_remote_files(None);
            ui.ctx().request_repaint();
        } else if let Some(path) = local_shortcut {
            if let Some(explorer) = self.explorer.as_mut() {
                explorer.local_path = path.to_string_lossy().into_owned();
            }
            self.refresh_local_files();
            ui.ctx().request_repaint();
        }
        if go_back {
            self.page = if self.active_connection.is_some() {
                Page::Connection
            } else {
                Page::Home
            };
        }
    }

    fn file_explorer_content(&mut self, ui: &mut egui::Ui) {
        let mut divider_changed = false;
        let mut expand_local = false;
        let mut expand_remote = false;
        let reveal_ips = self.reveal_ips;
        let (local_actions, remote_actions, pending) = {
            let Some(explorer) = self.explorer.as_mut() else {
                ui.vertical_centered(|ui| {
                    ui.add_space(60.0);
                    ui.label(
                        RichText::new("Open the File Explorer from a connection's Files button.")
                            .monospace()
                            .size(12.0)
                            .color(app_color(140, 140, 140)),
                    );
                });
                return;
            };
            let total_width = ui.available_width();
            let viewport_height = ui.ctx().screen_rect().size().y;
            // Measure the content-space Y where the split area starts (breadcrumb
            // + page header + gap above it) so the panes fill the viewport exactly
            // instead of relying on a fixed reserve that drifts with window size.
            let content_top = ui.cursor().min.y;
            let expanded_transfers = !explorer.transfers.is_empty() && explorer.transfers_expanded;
            // The transfer panel header is always drawn (~38px); its job list only
            // adds height while expanded.
            let transfer_h = 38.0
                + if expanded_transfers {
                    (explorer.transfers.len() as f32 * 24.0 + 12.0).min(154.0)
                } else {
                    0.0
                };
            // Chrome outside the scrollable content: topbar 56 + tabs 42 +
            // central-panel inner margins 24 (top) + 24 (bottom).
            let chrome = 146.0;
            let total_height =
                (viewport_height - chrome - transfer_h - content_top).clamp(320.0, 1600.0);
            let divider = 6.0;
            let strip = 30.0;
            let (local_actions, remote_actions) = if explorer.vertical_split {
                // The divider is always allocated, so both panes share `usable`.
                let usable = total_height - divider;
                let top_h = if explorer.local_collapsed {
                    strip
                } else if explorer.remote_collapsed {
                    (usable - strip).max(strip)
                } else {
                    (usable * explorer.split_ratio).clamp(200.0, (usable - 200.0).max(200.0))
                };
                let bottom_h = (usable - top_h).max(strip);
                ui.vertical(|ui| {
                    let local_actions = ui
                        .allocate_ui_with_layout(
                            Vec2::new(total_width, top_h),
                            egui::Layout::top_down(egui::Align::Min),
                            |top| {
                                if explorer.local_collapsed {
                                    egui::Frame::new()
                                        .fill(app_color(21, 21, 21))
                                        .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
                                        .corner_radius(10)
                                        .show(top, |ui| {
                                            ui.horizontal(|ui| {
                                                if icon_button(
                                                    ui,
                                                    "expand_local",
                                                    "Expand local panel",
                                                    true,
                                                    icon_expand,
                                                ) {
                                                    expand_local = true;
                                                }
                                                ui.label(
                                                    RichText::new("Local")
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(app_color(160, 160, 160)),
                                                );
                                            });
                                        });
                                    FilePaneActions::default()
                                } else {
                                    draw_file_pane(
                                        top,
                                        explorer,
                                        false,
                                        !explorer.active_remote,
                                        reveal_ips,
                                    )
                                }
                            },
                        )
                        .inner;
                    let (divider_rect, response) = ui
                        .allocate_exact_size(Vec2::new(total_width, divider), egui::Sense::drag());
                    let response = response.on_hover_cursor(egui::CursorIcon::ResizeVertical);
                    let divider_color = if response.hovered() || response.dragged() {
                        app_color(128, 128, 128)
                    } else {
                        app_color(38, 38, 38)
                    };
                    ui.painter().line_segment(
                        [divider_rect.left_center(), divider_rect.right_center()],
                        Stroke::new(1.0_f32, divider_color),
                    );
                    if response.dragged() {
                        if let Some(pointer) = ui.ctx().pointer_interact_pos() {
                            let start = divider_rect.top();
                            explorer.split_ratio =
                                ((pointer.y - start) / total_height).clamp(0.25, 0.75);
                            divider_changed = true;
                        }
                    }
                    if response.double_clicked() {
                        explorer.split_ratio = 0.5;
                        divider_changed = true;
                    }
                    let remote_actions = ui
                        .allocate_ui_with_layout(
                            Vec2::new(total_width, bottom_h),
                            egui::Layout::top_down(egui::Align::Min),
                            |bottom| {
                                if explorer.remote_collapsed {
                                    egui::Frame::new()
                                        .fill(app_color(21, 21, 21))
                                        .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
                                        .corner_radius(10)
                                        .show(bottom, |ui| {
                                            ui.horizontal(|ui| {
                                                if icon_button(
                                                    ui,
                                                    "expand_remote",
                                                    "Expand remote panel",
                                                    true,
                                                    icon_expand,
                                                ) {
                                                    expand_remote = true;
                                                }
                                                ui.label(
                                                    RichText::new(explorer.profile.name.clone())
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(app_color(160, 160, 160)),
                                                );
                                            });
                                        });
                                    FilePaneActions::default()
                                } else {
                                    draw_file_pane(
                                        bottom,
                                        explorer,
                                        true,
                                        explorer.active_remote,
                                        reveal_ips,
                                    )
                                }
                            },
                        )
                        .inner;
                    (local_actions, remote_actions)
                })
                .inner
            } else {
                let usable = total_width - divider;
                let left_w = if explorer.local_collapsed {
                    strip
                } else if explorer.remote_collapsed {
                    (usable - strip).max(strip)
                } else {
                    (usable * explorer.split_ratio).clamp(260.0, (usable - 260.0).max(260.0))
                };
                let right_w = (usable - left_w).max(strip);
                ui.horizontal(|ui| {
                    let local_actions = ui
                        .allocate_ui_with_layout(
                            Vec2::new(left_w, total_height),
                            egui::Layout::top_down(egui::Align::Min),
                            |left| {
                                if explorer.local_collapsed {
                                    egui::Frame::new()
                                        .fill(app_color(21, 21, 21))
                                        .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
                                        .corner_radius(10)
                                        .show(left, |ui| {
                                            ui.vertical_centered(|ui| {
                                                ui.add_space(6.0);
                                                if icon_button(
                                                    ui,
                                                    "expand_local",
                                                    "Expand local panel",
                                                    true,
                                                    icon_expand,
                                                ) {
                                                    expand_local = true;
                                                }
                                            });
                                        });
                                    FilePaneActions::default()
                                } else {
                                    draw_file_pane(
                                        left,
                                        explorer,
                                        false,
                                        !explorer.active_remote,
                                        reveal_ips,
                                    )
                                }
                            },
                        )
                        .inner;
                    let (divider_rect, response) = ui
                        .allocate_exact_size(Vec2::new(divider, total_height), egui::Sense::drag());
                    let response = response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                    let divider_color = if response.hovered() || response.dragged() {
                        app_color(128, 128, 128)
                    } else {
                        app_color(38, 38, 38)
                    };
                    ui.painter().line_segment(
                        [divider_rect.center_top(), divider_rect.center_bottom()],
                        Stroke::new(1.0_f32, divider_color),
                    );
                    if response.dragged() {
                        if let Some(pointer) = ui.ctx().pointer_interact_pos() {
                            let start = divider_rect.left() - left_w;
                            explorer.split_ratio =
                                ((pointer.x - start) / total_width).clamp(0.25, 0.75);
                            divider_changed = true;
                        }
                    }
                    if response.double_clicked() {
                        explorer.split_ratio = 0.5;
                        divider_changed = true;
                    }
                    let remote_actions = ui
                        .allocate_ui_with_layout(
                            Vec2::new(right_w, total_height),
                            egui::Layout::top_down(egui::Align::Min),
                            |right| {
                                if explorer.remote_collapsed {
                                    egui::Frame::new()
                                        .fill(app_color(21, 21, 21))
                                        .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
                                        .corner_radius(10)
                                        .show(right, |ui| {
                                            ui.vertical_centered(|ui| {
                                                ui.add_space(6.0);
                                                if icon_button(
                                                    ui,
                                                    "expand_remote",
                                                    "Expand remote panel",
                                                    true,
                                                    icon_expand,
                                                ) {
                                                    expand_remote = true;
                                                }
                                            });
                                        });
                                    FilePaneActions::default()
                                } else {
                                    draw_file_pane(
                                        right,
                                        explorer,
                                        true,
                                        explorer.active_remote,
                                        reveal_ips,
                                    )
                                }
                            },
                        )
                        .inner;
                    (local_actions, remote_actions)
                })
                .inner
            };
            if local_actions.activated {
                explorer.active_remote = false;
            }
            if remote_actions.activated {
                explorer.active_remote = true;
            }
            if local_actions.refresh {
                explorer.local_selected.clear();
            }
            if remote_actions.refresh {
                explorer.remote_selected.clear();
            }
            (
                local_actions,
                remote_actions,
                explorer.pending_host_key.clone(),
            )
        };
        if divider_changed || expand_local || expand_remote {
            if let Some(explorer) = self.explorer.as_mut() {
                if expand_local {
                    explorer.local_collapsed = false;
                }
                if expand_remote {
                    explorer.remote_collapsed = false;
                }
            }
            self.persist_explorer_layout();
        }
        if local_actions.refresh {
            self.refresh_local_files();
            ui.ctx().request_repaint();
        }
        if remote_actions.refresh {
            self.refresh_remote_files(None);
            ui.ctx().request_repaint();
        }
        if local_actions.toggle_hidden {
            if let Some(explorer) = self.explorer.as_mut() {
                explorer.local_show_hidden = !explorer.local_show_hidden;
            }
            self.persist_explorer_layout();
        }
        if remote_actions.toggle_hidden {
            if let Some(explorer) = self.explorer.as_mut() {
                explorer.remote_show_hidden = !explorer.remote_show_hidden;
            }
            self.persist_explorer_layout();
        }
        if local_actions.collapse == Some(false) {
            if let Some(explorer) = self.explorer.as_mut() {
                explorer.local_collapsed = true;
            }
            self.persist_explorer_layout();
        }
        if remote_actions.collapse == Some(true) {
            if let Some(explorer) = self.explorer.as_mut() {
                explorer.remote_collapsed = true;
            }
            self.persist_explorer_layout();
        }
        if local_actions.toggle_orientation || remote_actions.toggle_orientation {
            if let Some(explorer) = self.explorer.as_mut() {
                explorer.vertical_split = !explorer.vertical_split;
            }
            self.persist_explorer_layout();
        }
        if local_actions.upload_selected {
            self.transfer_selected(true);
        }
        if remote_actions.download_selected {
            self.transfer_selected(false);
        }
        if let Some((from, to)) = local_actions.rename_commit.clone() {
            self.spawn_rename(false, from, to);
        }
        if let Some((from, to)) = remote_actions.rename_commit.clone() {
            self.spawn_rename(true, from, to);
        }
        if let Some(path) = local_actions.reveal_request.clone() {
            reveal_in_file_manager(&path);
        }
        if let Some((path, size)) = remote_actions.download_request.clone() {
            self.open_download_dialog(path, size);
        }
        self.open_file_dialog_from_action(false, &local_actions);
        self.open_file_dialog_from_action(true, &remote_actions);
        for drop in local_actions.drops.into_iter().chain(remote_actions.drops) {
            self.start_drop_transfer(drop);
        }

        // ===== transfer panel =====
        let (jobs, any_running, running_count, has_finished, transfers_expanded) = self
            .explorer
            .as_ref()
            .map(|explorer| {
                (
                    explorer.transfers.clone(),
                    explorer
                        .transfers
                        .iter()
                        .any(|job| job.state == TransferJobState::Running),
                    explorer
                        .transfers
                        .iter()
                        .filter(|job| job.state == TransferJobState::Running)
                        .count(),
                    explorer
                        .transfers
                        .iter()
                        .any(|job| job.state != TransferJobState::Running),
                    explorer.transfers_expanded,
                )
            })
            .unwrap_or((Vec::new(), false, 0, false, false));
        let mut clear_finished = false;
        let mut cancel_ids: Vec<u64> = Vec::new();
        let mut retry_ids: Vec<u64> = Vec::new();
        let mut toggle_transfers = false;
        egui::Frame::new()
            .fill(app_color(21, 21, 21))
            .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
            .corner_radius(10)
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if icon_button(
                        ui,
                        "transfers_toggle",
                        if transfers_expanded {
                            "Collapse transfer list"
                        } else {
                            "Expand transfer list"
                        },
                        true,
                        if transfers_expanded {
                            icon_chevron_down
                        } else {
                            icon_chevron_right
                        },
                    ) {
                        toggle_transfers = !transfers_expanded;
                    }
                    ui.label(
                        RichText::new("Transfers")
                            .monospace()
                            .size(11.0)
                            .strong()
                            .color(app_color(200, 205, 212)),
                    );
                    if any_running {
                        ui.spinner();
                        ui.label(
                            RichText::new(format!("{running_count} running"))
                                .monospace()
                                .size(10.5)
                                .color(app_color(148, 148, 148)),
                        );
                    } else if !jobs.is_empty() {
                        ui.label(
                            RichText::new(format!("{} job(s)", jobs.len()))
                                .monospace()
                                .size(10.5)
                                .color(app_color(148, 148, 148)),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if has_finished && ui.small_button("Clear finished").clicked() {
                            clear_finished = true;
                        }
                    });
                });
                if transfers_expanded && !jobs.is_empty() {
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .id_salt("explorer-transfers")
                        .max_height(150.0)
                        .show(ui, |ui| {
                            for job in jobs.iter().rev() {
                                ui.horizontal(|ui| {
                                    let (icon_alloc, _) = ui.allocate_exact_size(
                                        Vec2::splat(18.0),
                                        egui::Sense::hover(),
                                    );
                                    if job.operation {
                                        icon_refresh(
                                            ui.painter(),
                                            icon_alloc.center(),
                                            app_color(160, 160, 160),
                                        );
                                    } else if job.upload {
                                        icon_upload(
                                            ui.painter(),
                                            icon_alloc.center(),
                                            app_color(90, 215, 160),
                                        );
                                    } else {
                                        icon_download(
                                            ui.painter(),
                                            icon_alloc.center(),
                                            app_color(245, 177, 92),
                                        );
                                    }
                                    ui.add_sized(
                                        Vec2::new(180.0, 18.0),
                                        egui::Label::new(
                                            RichText::new(job.name.clone()).monospace().size(11.0),
                                        )
                                        .truncate(),
                                    );
                                    match job.state {
                                        TransferJobState::Running => {
                                            if let Some(progress) = &job.progress {
                                                let done = progress.done.load(Ordering::Relaxed);
                                                let total = progress.total.load(Ordering::Relaxed);
                                                if total > 0 {
                                                    let fraction = (done as f32 / total as f32)
                                                        .clamp(0.0, 1.0);
                                                    ui.add(
                                                        egui::ProgressBar::new(fraction)
                                                            .desired_width(110.0)
                                                            .text(format!(
                                                                "{:.0}%",
                                                                fraction * 100.0
                                                            )),
                                                    );
                                                    let elapsed = job
                                                        .started
                                                        .elapsed()
                                                        .as_secs_f64()
                                                        .max(0.2);
                                                    let speed = done as f64 / elapsed;
                                                    let remaining =
                                                        (total as f64 - done as f64).max(0.0);
                                                    let eta = if speed > 0.0 {
                                                        remaining / speed
                                                    } else {
                                                        f64::INFINITY
                                                    };
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{} · {}/s · {}",
                                                            format_file_size(remaining as u64),
                                                            format_file_size(speed as u64),
                                                            format_transfer_eta(eta)
                                                        ))
                                                        .monospace()
                                                        .size(10.0)
                                                        .color(app_color(148, 148, 148)),
                                                    );
                                                } else {
                                                    ui.spinner();
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{} transferred",
                                                            format_file_size(done)
                                                        ))
                                                        .monospace()
                                                        .size(10.0)
                                                        .color(app_color(148, 148, 148)),
                                                    );
                                                }
                                            } else {
                                                ui.spinner();
                                                ui.label(
                                                    RichText::new("Working…")
                                                        .monospace()
                                                        .size(10.0)
                                                        .color(app_color(148, 148, 148)),
                                                );
                                            }
                                        }
                                        TransferJobState::Done => {
                                            ui.label(
                                                RichText::new("Done")
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(app_color(90, 215, 160)),
                                            );
                                            if let Some(message) = job.message.as_deref() {
                                                ui.label(
                                                    RichText::new(mask_ip_text(
                                                        message, reveal_ips,
                                                    ))
                                                    .monospace()
                                                    .size(10.0)
                                                    .color(app_color(148, 148, 148)),
                                                );
                                            }
                                        }
                                        TransferJobState::Failed => {
                                            ui.label(
                                                RichText::new("Failed")
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(app_color(240, 110, 100)),
                                            );
                                            if let Some(message) = job.message.as_deref() {
                                                ui.label(
                                                    RichText::new(mask_ip_text(
                                                        message, reveal_ips,
                                                    ))
                                                    .monospace()
                                                    .size(10.0)
                                                    .color(app_color(148, 148, 148)),
                                                );
                                            }
                                        }
                                        TransferJobState::Cancelled => {
                                            ui.label(
                                                RichText::new("Cancelled")
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(app_color(160, 160, 160)),
                                            );
                                        }
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if job.state == TransferJobState::Running
                                                && !job.operation
                                                && ui.small_button("Cancel").clicked()
                                            {
                                                cancel_ids.push(job.id);
                                            }
                                            if matches!(
                                                job.state,
                                                TransferJobState::Failed
                                                    | TransferJobState::Cancelled
                                            ) && !job.operation
                                                && ui.small_button("Retry").clicked()
                                            {
                                                retry_ids.push(job.id);
                                            }
                                        },
                                    );
                                });
                            }
                        });
                }
            });
        if toggle_transfers {
            if let Some(explorer) = self.explorer.as_mut() {
                explorer.transfers_expanded = toggle_transfers;
            }
        }
        if clear_finished {
            if let Some(explorer) = self.explorer.as_mut() {
                explorer
                    .transfers
                    .retain(|job| job.state == TransferJobState::Running);
            }
        }
        for id in cancel_ids {
            if let Some(explorer) = self.explorer.as_mut() {
                if let Some(job) = explorer.transfers.iter_mut().find(|job| job.id == id) {
                    if let Some(progress) = &job.progress {
                        progress.cancel.store(true, Ordering::Relaxed);
                    }
                }
            }
        }
        for id in retry_ids {
            self.retry_transfer(id);
        }

        if let Some(key) = pending {
            self.render_host_key_dialog(ui.ctx(), key);
        }
        self.render_explorer_dialog(ui.ctx());
    }

    fn render_host_key_dialog(&mut self, ctx: &egui::Context, key: files::PendingHostKey) {
        let mut cancel = false;
        let mut trust = false;
        let modal_response = egui::Modal::new(egui::Id::new("explorer-host-key-modal"))
            .backdrop_color(Color32::from_black_alpha(150))
            .frame(modal_frame())
            .show(ctx, |ui| {
                ui.set_width(460.0);
                modal_header(
                    ui,
                    icon_key,
                    "Verify SSH server identity",
                    "This server is not in your SSH known-hosts yet.",
                    soft_info_bg(),
                    app_color(96, 165, 250),
                );
                ui.add_space(16.0);
                dialog_info_card(ui, |ui| {
                    ui.label(
                        RichText::new(key.algorithm.to_uppercase())
                            .monospace()
                            .size(10.0)
                            .color(app_color(140, 140, 140)),
                    );
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(key.fingerprint.clone())
                                .monospace()
                                .size(11.5)
                                .color(app_color(232, 232, 232)),
                        )
                        .wrap(),
                    );
                });
                ui.add_space(12.0);
                ui.label(
                    RichText::new(
                        "Compare this fingerprint with the server administrator before trusting it. Trusting saves the key for future connections.",
                    )
                    .size(11.5)
                    .color(app_color(150, 150, 150)),
                );
                ui.add_space(16.0);
                dialog_separator(ui);
                ui.add_space(12.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if dialog_primary_button(ui, "Trust and connect").clicked() {
                        trust = true;
                    }
                    ui.add_space(8.0);
                    if dialog_cancel_button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if modal_response.should_close() {
            cancel = true;
        }
        if cancel {
            if let Some(explorer) = self.explorer.as_mut() {
                explorer.pending_host_key = None;
            }
        }
        if trust {
            self.refresh_remote_files(Some(key));
        }
    }

    fn render_explorer_dialog(&mut self, ctx: &egui::Context) {
        let Some((kind, remote, paths, parent, name, error)) =
            self.explorer.as_ref().and_then(|explorer| {
                let dialog = explorer.dialog.as_ref()?;
                Some((
                    dialog.kind,
                    dialog.remote,
                    dialog.paths.clone(),
                    dialog.parent.clone(),
                    dialog.name.clone(),
                    dialog.error.clone(),
                ))
            })
        else {
            return;
        };
        if kind == FileDialogKind::Download {
            self.render_download_dialog(ctx);
            return;
        }
        let mut name_edit = name;
        let mut error_edit = error;
        let mut confirm = false;
        let mut cancel = false;
        let modal_response = egui::Modal::new(egui::Id::new("explorer-operation-modal"))
            .backdrop_color(Color32::from_black_alpha(150))
            .frame(modal_frame())
            .show(ctx, |ui| {
                ui.set_width(450.0);
                match kind {
                    FileDialogKind::Delete => {
                        let count = paths.len();
                        modal_header(
                            ui,
                            icon_trash,
                            if count == 1 {
                                "Delete item?"
                            } else {
                                "Delete items?"
                            },
                            if remote {
                                "This permanently removes them from the remote server."
                            } else {
                                "They will be moved to your computer's Trash."
                            },
                            soft_danger_bg(),
                            app_color(240, 110, 100),
                        );
                        ui.add_space(16.0);
                        dialog_info_card(ui, |ui| {
                            for path in paths.iter().take(6) {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(path.display().to_string())
                                            .monospace()
                                            .size(11.0)
                                            .color(app_color(220, 220, 220)),
                                    )
                                    .truncate(),
                                );
                            }
                            if count > 6 {
                                ui.label(
                                    RichText::new(format!("and {} more item(s)", count - 6))
                                        .monospace()
                                        .size(10.5)
                                        .color(app_color(150, 150, 150)),
                                );
                            }
                        });
                        if remote {
                            ui.add_space(12.0);
                            ui.label(
                                RichText::new(
                                    "Folder contents are deleted as well. This action cannot be undone.",
                                )
                                .size(11.5)
                                .color(app_color(240, 110, 100)),
                            );
                        }
                    }
                    FileDialogKind::NewFolder => {
                        modal_header(
                            ui,
                            icon_folder_plus,
                            "New folder",
                            if remote {
                                "Create a folder on the remote server."
                            } else {
                                "Create a folder on this computer."
                            },
                            soft_amber_bg(),
                            app_color(245, 177, 92),
                        );
                        ui.add_space(16.0);
                        ui.label(
                            RichText::new("Parent folder")
                                .size(11.0)
                                .strong()
                                .color(app_color(180, 180, 180)),
                        );
                        ui.add_space(6.0);
                        dialog_info_card(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(parent.display().to_string())
                                        .monospace()
                                        .size(11.0)
                                        .color(app_color(180, 180, 180)),
                                )
                                .truncate(),
                            );
                        });
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new("Folder name")
                                .size(11.0)
                                .strong()
                                .color(app_color(180, 180, 180)),
                        );
                        ui.add_space(6.0);
                        let edit = ui.add(
                            egui::TextEdit::singleline(&mut name_edit)
                                .font(egui::TextStyle::Monospace)
                                .hint_text(RichText::new("New folder").color(placeholder_color()))
                                .desired_width(ui.available_width()),
                        );
                        if edit.changed() {
                            error_edit = None;
                        }
                    }
                    FileDialogKind::Move => {
                        modal_header(
                            ui,
                            icon_move,
                            "Move items",
                            &format!("{} item(s) selected", paths.len()),
                            soft_info_bg(),
                            app_color(125, 175, 225),
                        );
                        ui.add_space(16.0);
                        dialog_info_card(ui, |ui| {
                            for path in paths.iter().take(4) {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(path.display().to_string())
                                            .monospace()
                                            .size(11.0)
                                            .color(app_color(220, 220, 220)),
                                    )
                                    .truncate(),
                                );
                            }
                            if paths.len() > 4 {
                                ui.label(
                                    RichText::new(format!("and {} more item(s)", paths.len() - 4))
                                        .monospace()
                                        .size(10.5)
                                        .color(app_color(150, 150, 150)),
                                );
                            }
                        });
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new("Destination folder")
                                .size(11.0)
                                .strong()
                                .color(app_color(180, 180, 180)),
                        );
                        ui.add_space(6.0);
                        let edit = ui.add(
                            egui::TextEdit::singleline(&mut name_edit)
                                .font(egui::TextStyle::Monospace)
                                .hint_text(
                                    RichText::new("Absolute destination path…")
                                        .color(placeholder_color()),
                                )
                                .desired_width(ui.available_width()),
                        );
                        if edit.changed() {
                            error_edit = None;
                        }
                        ui.add_space(8.0);
                        if let Some(source) = paths.first().and_then(|path| path.file_name()) {
                            let trimmed = name_edit.trim();
                            let preview = if trimmed.is_empty() {
                                "Choose where to move the selected item(s).".to_owned()
                            } else {
                                format!(
                                    "Moves to {}",
                                    PathBuf::from(trimmed).join(source).display()
                                )
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(preview)
                                        .monospace()
                                        .size(10.5)
                                        .color(app_color(140, 140, 140)),
                                )
                                .truncate(),
                            );
                        }
                    }
                    FileDialogKind::Download => {}
                }
                if let Some(message) = error_edit.as_deref() {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(message)
                            .size(11.0)
                            .color(app_color(238, 128, 118)),
                    );
                }
                ui.add_space(16.0);
                dialog_separator(ui);
                ui.add_space(12.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    match kind {
                        FileDialogKind::Delete if remote => {
                            if dialog_danger_button(ui, "Delete permanently").clicked() {
                                confirm = true;
                            }
                        }
                        FileDialogKind::Delete => {
                            if dialog_danger_button(ui, "Move to Trash").clicked() {
                                confirm = true;
                            }
                        }
                        FileDialogKind::NewFolder => {
                            if dialog_primary_button(ui, "Create folder").clicked() {
                                confirm = true;
                            }
                        }
                        FileDialogKind::Move => {
                            if dialog_primary_button(ui, "Move here").clicked() {
                                confirm = true;
                            }
                        }
                        FileDialogKind::Download => {}
                    }
                    ui.add_space(8.0);
                    if dialog_cancel_button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if modal_response.should_close() {
            cancel = true;
        }
        if kind != FileDialogKind::Delete && ctx.input(|input| input.key_pressed(egui::Key::Enter))
        {
            confirm = true;
        }
        if cancel {
            if let Some(explorer) = self.explorer.as_mut() {
                explorer.dialog = None;
            }
            return;
        }
        if confirm && kind != FileDialogKind::Delete {
            let trimmed = name_edit.trim().to_owned();
            let validation = match kind {
                FileDialogKind::NewFolder => {
                    if trimmed.is_empty() {
                        Some("Enter a folder name.".to_owned())
                    } else if trimmed.contains('/') || trimmed.contains('\\') {
                        Some("Folder names cannot contain path separators.".to_owned())
                    } else if trimmed == "." || trimmed == ".." {
                        Some("That folder name is reserved.".to_owned())
                    } else {
                        None
                    }
                }
                FileDialogKind::Move => {
                    if trimmed.is_empty() {
                        Some("Enter a destination folder.".to_owned())
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(message) = validation {
                error_edit = Some(message);
                confirm = false;
            } else {
                name_edit = trimmed;
                error_edit = None;
            }
        }
        if let Some(explorer) = self.explorer.as_mut() {
            if let Some(dialog) = explorer.dialog.as_mut() {
                dialog.name = name_edit;
                dialog.error = error_edit;
            }
        }
        if confirm {
            self.execute_file_dialog();
        }
    }

    fn spawn_rename(&mut self, remote: bool, from: PathBuf, to: PathBuf) {
        let Some(explorer) = self.explorer.as_mut() else {
            return;
        };
        let profile_id = explorer.profile.id.clone();
        let profile = explorer.profile.clone();
        let job_id = explorer.next_transfer_id;
        explorer.next_transfer_id += 1;
        explorer.transfers.push(TransferJob {
            id: job_id,
            name: "Rename item".into(),
            upload: true,
            operation: true,
            source: from.clone(),
            target: to.clone(),
            state: TransferJobState::Running,
            started: std::time::Instant::now(),
            progress: None,
            message: None,
        });
        let data_dir = app_data_dir();
        let sender = self.explorer_sender.clone();
        self.runtime.spawn_blocking(move || {
            let result = if remote {
                files::rename_remote(&profile, &data_dir, &from, &to)
            } else {
                files::rename_local(&from, &to)
            }
            .map(|()| format!("Renamed to {}.", to.display()))
            .map_err(|error| error.to_string());
            let _ = sender.send(ExplorerEvent::Transfer(profile_id, job_id, result));
        });
    }

    fn retry_transfer(&mut self, job_id: u64) {
        let (profile, profile_id, source, target, upload, name) = {
            let Some(explorer) = self.explorer.as_ref() else {
                return;
            };
            let Some(job) = explorer.transfers.iter().find(|job| job.id == job_id) else {
                return;
            };
            if job.operation {
                return;
            }
            (
                explorer.profile.clone(),
                explorer.profile.id.clone(),
                job.source.clone(),
                job.target.clone(),
                job.upload,
                format!("{} (retry)", job.name),
            )
        };
        let data_dir = app_data_dir();
        let sender = self.explorer_sender.clone();
        let progress = files::TransferProgress::new(0);
        let new_id = {
            let Some(explorer) = self.explorer.as_mut() else {
                return;
            };
            let id = explorer.next_transfer_id;
            explorer.next_transfer_id += 1;
            explorer.transfers.push(TransferJob {
                id,
                name,
                upload,
                operation: false,
                source: source.clone(),
                target: target.clone(),
                state: TransferJobState::Running,
                started: std::time::Instant::now(),
                progress: Some(progress.clone()),
                message: None,
            });
            id
        };
        self.runtime.spawn_blocking(move || {
            let result = if upload {
                files::upload_path(&profile, &data_dir, &source, &target, Some(&progress))
                    .map(|destination| format!("Uploaded to {}", destination.display()))
            } else {
                files::download_path(&profile, &data_dir, &source, &target, Some(&progress))
                    .map(|destination| format!("Downloaded to {}", destination.display()))
            };
            let _ = sender.send(ExplorerEvent::Transfer(
                profile_id,
                new_id,
                result.map_err(|error| error.to_string()),
            ));
        });
    }
    fn routing_page(&mut self, ui: &mut egui::Ui) {
        Self::panel(ui, "Traffic routing", |ui| {
            ui.label(
                RichText::new("Choose which traffic uses this SSH tunnel.")
                    .size(12.0)
                    .color(app_color(160, 160, 160)),
            );
            ui.add_space(10.0);
            ui.columns(2, |columns| {
                for (index, (mode, title, description)) in [
                    (
                        RoutingMode::All,
                        "Route all traffic",
                        "Send all internet traffic through this tunnel.",
                    ),
                    (
                        RoutingMode::SelectedIps,
                        "Selected IPs",
                        "Route individual IP addresses only.",
                    ),
                    (
                        RoutingMode::SelectedSubnets,
                        "Selected subnets",
                        "Route CIDR networks through the tunnel.",
                    ),
                    (
                        RoutingMode::SelectedDomains,
                        "Selected domains",
                        "Route traffic for specific domain names.",
                    ),
                    (
                        RoutingMode::Hybrid,
                        "Hybrid",
                        "Combine IP addresses, subnets, and domains.",
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    form_choice_card(
                        &mut columns[index % 2],
                        &mut self.routing.mode,
                        mode,
                        title,
                        description,
                    );
                }
            });
            ui.add_space(8.0);
            ui.label(
                RichText::new("Traffic lists")
                    .size(14.0)
                    .strong()
                    .color(app_color(220, 220, 220)),
            );
            ui.label(
                RichText::new(
                    "Enter one address, network, or domain per line. Empty lists are ignored.",
                )
                .size(11.0)
                .color(app_color(160, 160, 160)),
            );
            ui.add_space(8.0);
            ui.columns(2, |columns| {
                routing_list_field(
                    &mut columns[0],
                    "IP addresses",
                    "Examples: 192.0.2.10 or 2001:db8::10",
                    "192.0.2.10",
                    &mut self.routing.ips,
                );
                routing_list_field(
                    &mut columns[1],
                    "Subnets",
                    "Use CIDR notation for network ranges.",
                    "192.0.2.0/24",
                    &mut self.routing.subnets,
                );
                routing_list_field(
                    &mut columns[0],
                    "Domains",
                    "Hostnames are matched as traffic destinations.",
                    "api.example.com",
                    &mut self.routing.domains,
                );
                routing_list_field(
                    &mut columns[1],
                    "Excluded networks",
                    "These destinations bypass the tunnel.",
                    "198.51.100.0/24",
                    &mut self.routing.exclusions,
                );
            });
            ui.add_space(8.0);
            egui::Frame::new()
                .fill(app_color(43, 43, 43))
                .corner_radius(10)
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |dns| {
                    dns.label(
                        RichText::new("DNS")
                            .size(13.0)
                            .strong()
                            .color(app_color(220, 220, 220)),
                    );
                    dns.add_space(6.0);
                    dns.checkbox(
                        &mut self.routing.remote_dns,
                        "Resolve DNS through the SSH server",
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                    dns.checkbox(&mut self.routing.dns_enabled, "Capture local DNS requests")
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                });
            if Self::primary_button(ui, "Save Routing").clicked() {
                let result = if let Err(message) = validate_routing_profile(&self.routing) {
                    Err(errors::Error::Validation(message))
                } else {
                    self.runtime
                        .block_on(async {
                            self.state
                                .routing_manager
                                .lock()
                                .await
                                .apply(&self.routing)
                                .await
                        })
                        .and_then(|applied| {
                            self.routing = applied.clone();
                            self.runtime.block_on(routing_db::upsert_routing_profile(
                                &self.state.database,
                                &applied,
                            ))
                        })
                };
                self.message = Some(
                    result
                        .map(|_| "Routing settings saved.".to_owned())
                        .unwrap_or_else(|e| e.to_string()),
                );
            }
        });
    }
    fn tools_page(&mut self, ui: &mut egui::Ui) {
        Self::panel(ui, "Network Diagnostics", |ui| {
            field(ui, "Endpoint URL", &mut self.endpoint);
            if ui.button("Test endpoint").clicked() {
                let endpoint = self.endpoint.clone();
                let sender = self.diagnostic_sender.clone();
                self.diagnostic = Some("Testing endpoint…".into());
                self.runtime.spawn(async move {
                    let start = tokio::time::Instant::now();
                    let message = match reqwest::get(&endpoint).await {
                        Ok(r) => format!(
                            "{}  HTTP {}  ({} ms)",
                            if r.status().is_success() {
                                "PASS"
                            } else {
                                "FAIL"
                            },
                            r.status(),
                            start.elapsed().as_millis()
                        ),
                        Err(e) => format!("FAIL  {e}"),
                    };
                    let _ = sender.send(message);
                });
            }
            field(ui, "DNS domain", &mut self.domain);
            if ui.button("Test DNS").clicked() {
                let domain = self.domain.clone();
                let sender = self.diagnostic_sender.clone();
                self.diagnostic = Some("Testing DNS…".into());
                self.runtime.spawn(async move {
                    let message = match tokio::net::lookup_host((domain.as_str(), 443)).await {
                        Ok(_) => format!("PASS  DNS lookup succeeded for {domain}"),
                        Err(e) => format!("FAIL  {e}"),
                    };
                    let _ = sender.send(message);
                });
            }
            if ui.button("Check public IP").clicked() {
                let sender = self.diagnostic_sender.clone();
                let services = self
                    .settings
                    .get("ipCheckServices")
                    .and_then(|value| serde_json::from_str::<Vec<String>>(value).ok())
                    .unwrap_or_else(|| vec!["https://api.ipify.org".into()]);
                self.diagnostic = Some("Checking public IP…".into());
                self.runtime.spawn(async move {
                    let message = crate::fetch_public_ip(&services)
                        .await
                        .unwrap_or_else(|e| e.to_string());
                    let _ = sender.send(message);
                });
            }
            if let Some(d) = &self.diagnostic {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(mask_ip_text(d, self.reveal_ips));
                    if ui.small_button("Copy").clicked() {
                        ui.ctx().copy_text(d.clone());
                    }
                });
            }
        });
    }
    fn logs_page(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.button("Clear").clicked() {
                self.confirm_clear_logs = true;
            }
            if ui.button("Export JSON…").clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name("sshpilot-logs.json")
                    .save_file()
                {
                    let data =
                        serde_json::to_string_pretty(&self.state.logs.list()).unwrap_or_default();
                    self.message = Some(
                        std::fs::write(&path, data)
                            .map(|_| format!("Logs exported to {}", path.display()))
                            .unwrap_or_else(|e| e.to_string()),
                    );
                }
            }
        });
        ui.add_space(8.0);
        Self::panel(
            ui,
            "Application, SSH, routing, DNS and tunnel activity",
            |ui| {
                self.show_logs(ui, 500);
            },
        );
    }
    fn settings_page(&mut self, ui: &mut egui::Ui) {
        let sections = [
            "Application",
            "Tunnel Library",
            "Routing",
            "Dev Tools",
            "Logs",
        ];
        let mut select_section = None;
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(168.0);
                ui.add_space(2.0);
                for (index, label) in sections.iter().enumerate() {
                    let active = self.settings_section == index;
                    let (rect, response) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 32.0),
                        egui::Sense::click(),
                    );
                    if response.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if active || response.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            egui::CornerRadius::same(6),
                            app_color(21, 21, 21),
                        );
                    }
                    ui.painter().text(
                        rect.left_center() + Vec2::new(12.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        *label,
                        egui::FontId::monospace(13.0),
                        if active {
                            app_color(237, 237, 237)
                        } else if response.hovered() {
                            app_color(200, 200, 200)
                        } else {
                            app_color(160, 160, 160)
                        },
                    );
                    if response.clicked() {
                        select_section = Some(index);
                    }
                    ui.add_space(2.0);
                }
            });
            ui.add_space(16.0);
            ui.vertical(|ui| match self.settings_section {
                1 => self.servers_page(ui),
                2 => self.routing_page(ui),
                3 => self.tools_page(ui),
                4 => self.logs_page(ui),
                _ => self.settings_application_section(ui),
            });
        });
        if let Some(index) = select_section {
            self.settings_section = index;
        }
    }
    fn settings_application_section(&mut self, ui: &mut egui::Ui) {
        let mut auto = self.settings.get("autoLaunch").is_some_and(|x| x == "true");
        let selected_theme = ThemeMode::from_setting(
            self.settings
                .get("theme")
                .map(|value| value.as_str())
                .unwrap_or("dark"),
        );
        let mut picked_theme = None;
        let mut tray = self
            .settings
            .get("minimizeToTray")
            .is_some_and(|x| x == "true");
        let mut services = self
            .settings
            .get("ipCheckServices")
            .and_then(|x| serde_json::from_str::<Vec<String>>(x).ok())
            .unwrap_or_else(|| {
                vec![
                    "https://api.ipify.org".into(),
                    "https://ifconfig.me/ip".into(),
                ]
            });
        Self::panel(ui, "Application", |ui| {
            ui.add_enabled(
                false,
                egui::Checkbox::new(&mut tray, "Minimize to tray (unavailable in native build)"),
            );
            ui.small("Active tunnels are stopped when the app exits.");
            ui.checkbox(&mut auto, "Launch at login")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
        });
        ui.add_space(10.0);
        Self::panel(ui, "Appearance", |ui| {
            ui.label("Choose the theme used across the whole app.");
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                for mode in ThemeMode::ALL {
                    if ui
                        .selectable_label(mode == selected_theme, mode.label())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        picked_theme = Some(mode);
                    }
                }
            });
            ui.add_space(6.0);
            ui.small("Theme changes apply immediately and stay on this device.");
        });
        if let Some(mode) = picked_theme {
            let ctx = ui.ctx().clone();
            self.apply_theme(mode, &ctx);
        }
        ui.add_space(10.0);
        Self::panel(ui, "Public IP Verification", |ui| {
            let mut remove_service = None;
            let can_remove_service = services.len() > 1;
            for (index, service) in services.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(service);
                    if can_remove_service && ui.small_button("Remove").clicked() {
                        remove_service = Some(index);
                    }
                });
            }
            if let Some(index) = remove_service {
                services.remove(index);
            }
            if ui.button("+ Add Service").clicked() {
                services.push(String::new());
            }
            if services.len() > 1 && ui.button("Remove last service").clicked() {
                services.pop();
            }
            if Self::primary_button(ui, "Save Settings").clicked() {
                let cleaned_services = services
                    .iter()
                    .map(|service| service.trim().to_owned())
                    .filter(|service| !service.is_empty())
                    .collect::<Vec<_>>();
                let validation = if cleaned_services.is_empty() {
                    Err(errors::Error::Validation(
                        "Add at least one public IP verification service.".into(),
                    ))
                } else if cleaned_services.iter().any(|service| {
                    reqwest::Url::parse(service)
                        .map_or(true, |url| !matches!(url.scheme(), "http" | "https"))
                }) {
                    Err(errors::Error::Validation(
                        "Verification services must use HTTP or HTTPS.".into(),
                    ))
                } else {
                    Ok(())
                };
                let result = validation.and_then(|()| {
                    self.runtime.block_on(async {
                        platform::set_auto_launch(auto)
                            .map_err(|e| errors::Error::Diagnostic(e.to_string()))?;
                        settings::set_setting(
                            &self.state.database,
                            "autoLaunch",
                            if auto { "true" } else { "false" },
                        )
                        .await?;
                        settings::set_setting(
                            &self.state.database,
                            "minimizeToTray",
                            if tray { "true" } else { "false" },
                        )
                        .await?;
                        settings::set_setting(
                            &self.state.database,
                            "ipCheckServices",
                            &serde_json::to_string(&cleaned_services).unwrap_or_default(),
                        )
                        .await?;
                        Ok::<(), errors::Error>(())
                    })
                });
                if result.is_ok() {
                    self.state.minimize_to_tray.store(tray, Ordering::Relaxed);
                    self.settings.insert("autoLaunch".into(), auto.to_string());
                    self.settings
                        .insert("minimizeToTray".into(), tray.to_string());
                    self.settings.insert(
                        "ipCheckServices".into(),
                        serde_json::to_string(&cleaned_services).unwrap_or_default(),
                    );
                    self.refresh_original_ip();
                }
                self.message = Some(
                    result
                        .map(|_| "Settings saved.".to_owned())
                        .unwrap_or_else(|e| e.to_string()),
                );
            }
        });
    }
    fn panel(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
        egui::Frame::group(ui.style())
            .fill(app_color(21, 21, 21))
            .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
            .corner_radius(10)
            .inner_margin(egui::Margin::same(16))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(title)
                        .size(13.0)
                        .strong()
                        .color(app_color(220, 220, 220)),
                );
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(8.0);
                add(ui);
            });
    }
    fn primary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
        ui.add(
            egui::Button::new(RichText::new(label).strong().color(app_color(35, 35, 35)))
                .fill(app_color(210, 210, 210))
                .corner_radius(8)
                .stroke(Stroke::NONE),
        )
    }
    fn eye_button(ui: &mut egui::Ui, visible: bool) -> egui::Response {
        let response = ui
            .add_sized(Vec2::new(28.0, 24.0), egui::Button::new(""))
            .on_hover_text(if visible {
                "Hide IP addresses"
            } else {
                "Show IP addresses"
            });
        let rect = response.rect.shrink(5.0);
        let center = rect.center();
        let color = if response.hovered() {
            app_color(225, 225, 225)
        } else {
            app_color(180, 180, 180)
        };
        let mut upper = Vec::with_capacity(13);
        let mut lower = Vec::with_capacity(13);
        for index in 0..=12 {
            let x = -7.0 + index as f32 * (14.0 / 12.0);
            let y = 4.0 * (1.0 - (x / 7.0).powi(2)).sqrt();
            upper.push(center + Vec2::new(x, -y));
            lower.push(center + Vec2::new(x, y));
        }
        let stroke = Stroke::new(1.5_f32, color);
        ui.painter().add(egui::Shape::line(upper, stroke));
        ui.painter().add(egui::Shape::line(lower, stroke));
        if !visible {
            ui.painter().circle_filled(center, 2.2, color);
        } else {
            ui.painter().circle_stroke(center, 2.2, stroke);
            ui.painter().line_segment(
                [rect.left_bottom(), rect.right_top()],
                Stroke::new(1.5_f32, color),
            );
        }
        response
    }
    fn show_logs(&self, ui: &mut egui::Ui, limit: usize) {
        let logs = self.state.logs.list();
        if logs.is_empty() {
            ui.label("No activity yet.");
        }
        for e in logs.iter().take(limit) {
            let target = if e.target == "sshuttle" {
                "Tunnel"
            } else {
                &e.target
            };
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{:?}  {}", e.level, target))
                        .monospace()
                        .color(app_color(175, 175, 175)),
                );
                ui.label(
                    RichText::new(mask_ip_text(&e.message, self.reveal_ips))
                        .monospace()
                        .color(app_color(190, 199, 214)),
                );
            });
        }
    }
}

#[derive(Clone, Copy)]
enum TunnelAction {
    Edit,
    Test,
    Connect,
    Disconnect,
    Delete,
    Files,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileGlyphKind {
    Image,
    Archive,
    Code,
    Config,
    Doc,
    Pdf,
    Plain,
}

fn file_glyph_kind(name: &str, ext: &str) -> FileGlyphKind {
    if matches!(
        ext,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico"
    ) {
        return FileGlyphKind::Image;
    }
    if matches!(
        ext,
        "zip" | "tar" | "gz" | "tgz" | "rar" | "7z" | "xz" | "bz2"
    ) {
        return FileGlyphKind::Archive;
    }
    if matches!(
        ext,
        "rs" | "go"
            | "js"
            | "mjs"
            | "ts"
            | "jsx"
            | "tsx"
            | "vue"
            | "svelte"
            | "html"
            | "htm"
            | "css"
            | "scss"
            | "sass"
            | "less"
            | "php"
            | "py"
            | "rb"
            | "java"
            | "kt"
            | "kts"
            | "c"
            | "h"
            | "cpp"
            | "hpp"
            | "cc"
            | "cs"
            | "swift"
            | "sql"
            | "sh"
            | "bash"
            | "zsh"
            | "fish"
            | "ps1"
            | "lua"
            | "r"
            | "pl"
            | "ex"
            | "exs"
            | "zig"
            | "dart"
            | "toml"
    ) {
        return FileGlyphKind::Code;
    }
    if matches!(
        ext,
        "json"
            | "yaml"
            | "yml"
            | "ini"
            | "xml"
            | "env"
            | "conf"
            | "cfg"
            | "lock"
            | "editorconfig"
            | "properties"
    ) || name.starts_with(".env")
        || name == ".gitignore"
        || name == ".gitattributes"
        || [
            "dockerfile",
            "makefile",
            "artisan",
            "composer.json",
            "package.json",
            "cargo.toml",
            "cargo.lock",
            ".npmrc",
            ".yarnrc",
        ]
        .contains(&name)
    {
        return FileGlyphKind::Config;
    }
    if ext == "pdf" {
        return FileGlyphKind::Pdf;
    }
    if matches!(ext, "md" | "txt" | "rst" | "doc" | "docx" | "csv" | "log") {
        return FileGlyphKind::Doc;
    }
    FileGlyphKind::Plain
}

fn paint_file_icon(painter: &egui::Painter, rect: egui::Rect, entry: &files::Entry) {
    let center = rect.center();
    let name = entry.name.to_ascii_lowercase();
    let ext = entry
        .path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if entry.is_dir && !entry.is_symlink {
        let color = if name == ".git" {
            app_color(160, 160, 160)
        } else if name.starts_with('.') {
            app_color(170, 150, 105)
        } else {
            app_color(233, 178, 76)
        };
        let tab = egui::Rect::from_min_size(center + Vec2::new(-7.0, -5.0), Vec2::new(6.0, 2.5));
        let body = egui::Rect::from_min_size(center + Vec2::new(-7.0, -3.0), Vec2::new(14.0, 8.0));
        painter.rect_filled(tab, egui::CornerRadius::same(1), color);
        painter.rect_filled(body, egui::CornerRadius::same(2), color);
        if entry.is_symlink {
            paint_symlink_badge(painter, rect);
        }
        return;
    }
    let kind = file_glyph_kind(&name, &ext);
    let accent = match kind {
        FileGlyphKind::Image => app_color(167, 139, 250),
        FileGlyphKind::Archive => app_color(245, 158, 11),
        FileGlyphKind::Code => app_color(96, 165, 250),
        FileGlyphKind::Config => app_color(152, 152, 152),
        FileGlyphKind::Doc => app_color(45, 212, 191),
        FileGlyphKind::Pdf => app_color(248, 113, 113),
        FileGlyphKind::Plain => app_color(136, 136, 136),
    };
    let page = egui::Rect::from_center_size(center, Vec2::new(11.0, 14.0));
    painter.rect_filled(page, egui::CornerRadius::same(1), app_color(28, 28, 28));
    painter.rect_stroke(
        page,
        egui::CornerRadius::same(1),
        Stroke::new(1.1_f32, app_color(96, 96, 96)),
        egui::StrokeKind::Inside,
    );
    let p = |x: f32, y: f32| center + Vec2::new(x, y);
    match kind {
        FileGlyphKind::Image => {
            let stroke = Stroke::new(1.2_f32, accent);
            painter.line_segment([p(-3.5, 2.5), p(-1.0, -0.5)], stroke);
            painter.line_segment([p(-1.0, -0.5), p(1.0, 1.5)], stroke);
            painter.line_segment([p(1.0, 1.5), p(3.0, -1.0)], stroke);
            painter.circle_filled(p(2.6, -3.0), 1.1, accent);
        }
        FileGlyphKind::Archive => {
            painter.rect_stroke(
                egui::Rect::from_center_size(p(0.0, 1.0), Vec2::new(6.0, 5.0)),
                egui::CornerRadius::same(1),
                Stroke::new(1.1_f32, accent),
                egui::StrokeKind::Inside,
            );
            painter.line_segment([p(0.0, -4.5), p(0.0, -1.5)], Stroke::new(1.1_f32, accent));
        }
        FileGlyphKind::Code => {
            let stroke = Stroke::new(1.2_f32, accent);
            painter.line_segment([p(-1.5, -2.5), p(-4.0, 0.0)], stroke);
            painter.line_segment([p(-4.0, 0.0), p(-1.5, 2.5)], stroke);
            painter.line_segment([p(1.5, -2.5), p(4.0, 0.0)], stroke);
            painter.line_segment([p(4.0, 0.0), p(1.5, 2.5)], stroke);
        }
        FileGlyphKind::Config => {
            painter.circle_stroke(p(0.0, 0.0), 2.4, Stroke::new(1.1_f32, accent));
            painter.circle_filled(p(0.0, 0.0), 0.9, accent);
        }
        FileGlyphKind::Doc => {
            let stroke = Stroke::new(1.0_f32, accent);
            painter.line_segment([p(-3.0, -2.5), p(3.0, -2.5)], stroke);
            painter.line_segment([p(-3.0, 0.0), p(1.5, 0.0)], stroke);
            painter.line_segment([p(-3.0, 2.5), p(2.5, 2.5)], stroke);
        }
        FileGlyphKind::Pdf => {
            painter.rect_filled(
                egui::Rect::from_min_size(page.min + Vec2::new(0.0, 0.0), Vec2::new(11.0, 3.0)),
                egui::CornerRadius::same(1),
                accent,
            );
            let stroke = Stroke::new(1.0_f32, app_color(125, 125, 125));
            painter.line_segment([p(-3.0, 1.5), p(3.0, 1.5)], stroke);
            painter.line_segment([p(-3.0, 3.5), p(1.0, 3.5)], stroke);
        }
        FileGlyphKind::Plain => {}
    }
    if entry.is_symlink {
        paint_symlink_badge(painter, rect);
    }
}

fn paint_symlink_badge(painter: &egui::Painter, rect: egui::Rect) {
    let base = rect.right_bottom() - Vec2::new(3.0, 2.0);
    let stroke = Stroke::new(1.2_f32, app_color(210, 210, 210));
    painter.line_segment([base, base + Vec2::new(3.0, -3.0)], stroke);
    painter.line_segment(
        [base + Vec2::new(3.0, -3.0), base + Vec2::new(1.2, -3.0)],
        stroke,
    );
    painter.line_segment(
        [base + Vec2::new(3.0, -3.0), base + Vec2::new(3.0, -1.2)],
        stroke,
    );
}

fn icon_button(
    ui: &mut egui::Ui,
    _id: &str,
    tooltip: &str,
    enabled: bool,
    draw: impl FnOnce(&egui::Painter, egui::Pos2, Color32),
) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::click());
    let center = rect.center();
    if response.hovered() && enabled {
        ui.painter().rect_filled(
            rect.shrink(2.0),
            egui::CornerRadius::same(4),
            app_color(33, 33, 33),
        );
    }
    let color = if !enabled {
        app_color(82, 82, 82)
    } else if response.hovered() {
        app_color(244, 244, 244)
    } else {
        app_color(158, 158, 158)
    };
    draw(ui.painter(), center, color);
    let clicked = response.clicked();
    response
        .on_hover_text(tooltip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    clicked && enabled
}

#[cfg(target_os = "macos")]
fn macos_window_controls(ui: &mut egui::Ui) {
    #[derive(Clone, Copy)]
    enum Control {
        Close,
        Minimize,
        Maximize,
    }

    let focused = ui.input(|input| input.focused);
    let previously_maximized = ui.input(|input| input.viewport().maximized.unwrap_or(false));
    let spacing = ui.spacing().item_spacing.x;
    ui.spacing_mut().item_spacing.x = 6.0;
    for kind in [Control::Close, Control::Minimize, Control::Maximize] {
        let (rect, response) = ui.allocate_exact_size(Vec2::new(14.0, 30.0), egui::Sense::click());
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        let center = rect.center();
        let down = response.is_pointer_button_down_on();
        let hovered = response.hovered() || down;
        let (base, hover, active, glyph) = match kind {
            Control::Close => (
                Color32::from_rgb(255, 95, 86),
                Color32::from_rgb(255, 114, 105),
                Color32::from_rgb(214, 69, 62),
                Color32::from_rgb(82, 17, 14),
            ),
            Control::Minimize => (
                Color32::from_rgb(254, 188, 46),
                Color32::from_rgb(255, 204, 88),
                Color32::from_rgb(214, 156, 32),
                Color32::from_rgb(88, 56, 6),
            ),
            Control::Maximize => (
                Color32::from_rgb(40, 200, 64),
                Color32::from_rgb(68, 218, 88),
                Color32::from_rgb(28, 164, 50),
                Color32::from_rgb(10, 70, 19),
            ),
        };
        let fill = if down {
            active
        } else if hovered {
            hover
        } else if focused {
            base
        } else if LIGHT_THEME.load(Ordering::Relaxed) {
            Color32::from_gray(205)
        } else {
            Color32::from_gray(74)
        };
        ui.painter().circle_filled(center, 6.0, fill);
        if hovered {
            let stroke = Stroke::new(1.25_f32, glyph);
            match kind {
                Control::Close => {
                    let d = 2.2;
                    ui.painter().line_segment(
                        [center + Vec2::new(-d, -d), center + Vec2::new(d, d)],
                        stroke,
                    );
                    ui.painter().line_segment(
                        [center + Vec2::new(-d, d), center + Vec2::new(d, -d)],
                        stroke,
                    );
                }
                Control::Minimize => {
                    let d = 2.6;
                    ui.painter().line_segment(
                        [center + Vec2::new(-d, 0.0), center + Vec2::new(d, 0.0)],
                        stroke,
                    );
                }
                Control::Maximize => {
                    if previously_maximized {
                        // Restore: two overlapping windows.
                        let back = egui::Rect::from_min_max(
                            center + Vec2::new(-3.0, -3.0),
                            center + Vec2::new(1.5, 1.5),
                        );
                        let front = egui::Rect::from_min_max(
                            center + Vec2::new(-1.5, -1.5),
                            center + Vec2::new(3.0, 3.0),
                        );
                        ui.painter().rect_stroke(
                            back,
                            egui::CornerRadius::same(1),
                            stroke,
                            egui::StrokeKind::Inside,
                        );
                        ui.painter()
                            .rect_filled(front, egui::CornerRadius::same(1), hover);
                        ui.painter().rect_stroke(
                            front,
                            egui::CornerRadius::same(1),
                            stroke,
                            egui::StrokeKind::Inside,
                        );
                    } else {
                        // Maximize: a single zoomed window.
                        let rect = egui::Rect::from_min_max(
                            center + Vec2::new(-2.6, -2.6),
                            center + Vec2::new(2.6, 2.6),
                        );
                        ui.painter().rect_stroke(
                            rect,
                            egui::CornerRadius::same(1),
                            stroke,
                            egui::StrokeKind::Inside,
                        );
                    }
                }
            }
        }
        if response.clicked() {
            match kind {
                Control::Close => {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Control::Minimize => {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
                Control::Maximize => {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Maximized(!previously_maximized));
                }
            }
        }
    }
    ui.spacing_mut().item_spacing.x = spacing;
}

fn icon_chevron_left(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.6_f32, color);
    painter.line_segment([c + Vec2::new(2.0, -4.0), c + Vec2::new(-2.0, 0.0)], stroke);
    painter.line_segment([c + Vec2::new(-2.0, 0.0), c + Vec2::new(2.0, 4.0)], stroke);
}

fn icon_chevron_right(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.6_f32, color);
    painter.line_segment([c + Vec2::new(-2.0, -4.0), c + Vec2::new(2.0, 0.0)], stroke);
    painter.line_segment([c + Vec2::new(2.0, 0.0), c + Vec2::new(-2.0, 4.0)], stroke);
}

fn icon_chevron_down(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.6_f32, color);
    painter.line_segment([c + Vec2::new(-4.0, -2.0), c + Vec2::new(0.0, 2.0)], stroke);
    painter.line_segment([c + Vec2::new(0.0, 2.0), c + Vec2::new(4.0, -2.0)], stroke);
}

fn icon_arrow_up(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.6_f32, color);
    painter.line_segment([c + Vec2::new(0.0, 4.5), c + Vec2::new(0.0, -4.0)], stroke);
    painter.line_segment(
        [c + Vec2::new(-3.0, -1.0), c + Vec2::new(0.0, -4.0)],
        stroke,
    );
    painter.line_segment([c + Vec2::new(3.0, -1.0), c + Vec2::new(0.0, -4.0)], stroke);
}

fn icon_home(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    painter.line_segment([c + Vec2::new(-5.5, 0.0), c + Vec2::new(0.0, -4.5)], stroke);
    painter.line_segment([c + Vec2::new(0.0, -4.5), c + Vec2::new(5.5, 0.0)], stroke);
    painter.rect_stroke(
        egui::Rect::from_min_max(c + Vec2::new(-3.5, 0.0), c + Vec2::new(3.5, 4.5)),
        egui::CornerRadius::same(1),
        stroke,
        egui::StrokeKind::Inside,
    );
}

fn icon_refresh(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.5_f32, color);
    painter.circle_stroke(c, 4.0, stroke);
    painter.line_segment([c + Vec2::new(1.5, -5.2), c + Vec2::new(4.6, -3.4)], stroke);
    painter.line_segment([c + Vec2::new(4.6, -3.4), c + Vec2::new(2.6, -0.6)], stroke);
}

fn icon_folder_plus(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    painter.rect_stroke(
        egui::Rect::from_min_max(c + Vec2::new(-5.5, -3.0), c + Vec2::new(5.5, 4.5)),
        egui::CornerRadius::same(1),
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.line_segment(
        [c + Vec2::new(-5.5, -3.0), c + Vec2::new(-2.0, -3.0)],
        stroke,
    );
    painter.line_segment(
        [c + Vec2::new(-2.0, -3.0), c + Vec2::new(-0.5, -5.0)],
        stroke,
    );
    painter.line_segment(
        [c + Vec2::new(2.0, 0.5), c + Vec2::new(6.0, 0.5)],
        Stroke::new(1.5_f32, color),
    );
    painter.line_segment(
        [c + Vec2::new(4.0, -1.5), c + Vec2::new(4.0, 2.5)],
        Stroke::new(1.5_f32, color),
    );
}

fn icon_eye(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.3_f32, color);
    for flip in [-1.0_f32, 1.0] {
        let points = [
            Vec2::new(-5.5, 0.0),
            Vec2::new(-3.0, -2.4 * flip),
            Vec2::new(0.0, -3.2 * flip),
            Vec2::new(3.0, -2.4 * flip),
            Vec2::new(5.5, 0.0),
        ];
        for pair in points.windows(2) {
            painter.line_segment([c + pair[0], c + pair[1]], stroke);
        }
    }
    painter.circle_filled(c, 1.6, color);
}

fn icon_eye_off(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    icon_eye(painter, c, color);
    painter.line_segment(
        [c + Vec2::new(-5.0, 4.0), c + Vec2::new(5.0, -4.0)],
        Stroke::new(1.4_f32, color),
    );
}

fn icon_search(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.5_f32, color);
    painter.circle_stroke(c + Vec2::new(-1.0, -1.0), 3.2, stroke);
    painter.line_segment([c + Vec2::new(1.4, 1.4), c + Vec2::new(4.5, 4.5)], stroke);
}

fn icon_upload(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.5_f32, color);
    painter.line_segment([c + Vec2::new(0.0, 2.0), c + Vec2::new(0.0, -4.5)], stroke);
    painter.line_segment(
        [c + Vec2::new(-2.5, -2.0), c + Vec2::new(0.0, -4.5)],
        stroke,
    );
    painter.line_segment([c + Vec2::new(2.5, -2.0), c + Vec2::new(0.0, -4.5)], stroke);
    painter.line_segment([c + Vec2::new(-4.5, 4.5), c + Vec2::new(4.5, 4.5)], stroke);
}

fn icon_download(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.5_f32, color);
    painter.line_segment([c + Vec2::new(0.0, -4.5), c + Vec2::new(0.0, 2.0)], stroke);
    painter.line_segment([c + Vec2::new(-2.5, -0.5), c + Vec2::new(0.0, 2.0)], stroke);
    painter.line_segment([c + Vec2::new(2.5, -0.5), c + Vec2::new(0.0, 2.0)], stroke);
    painter.line_segment([c + Vec2::new(-4.5, 4.5), c + Vec2::new(4.5, 4.5)], stroke);
}

fn icon_collapse(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    painter.rect_stroke(
        egui::Rect::from_center_size(c, Vec2::new(12.0, 10.0)),
        egui::CornerRadius::same(2),
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.line_segment(
        [c + Vec2::new(-2.0, -5.0), c + Vec2::new(-2.0, 5.0)],
        stroke,
    );
}

fn icon_split_h(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    painter.rect_stroke(
        egui::Rect::from_center_size(c, Vec2::new(12.0, 10.0)),
        egui::CornerRadius::same(2),
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.line_segment([c + Vec2::new(0.0, -5.0), c + Vec2::new(0.0, 5.0)], stroke);
}

fn icon_split_v(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    painter.rect_stroke(
        egui::Rect::from_center_size(c, Vec2::new(12.0, 10.0)),
        egui::CornerRadius::same(2),
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.line_segment([c + Vec2::new(-6.0, 0.0), c + Vec2::new(6.0, 0.0)], stroke);
}

fn icon_copy(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.3_f32, color);
    painter.rect_stroke(
        egui::Rect::from_min_max(c + Vec2::new(-4.5, -3.0), c + Vec2::new(2.0, 4.5)),
        egui::CornerRadius::same(1),
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.line_segment(
        [c + Vec2::new(-1.5, -4.5), c + Vec2::new(4.5, -4.5)],
        stroke,
    );
    painter.line_segment([c + Vec2::new(4.5, -4.5), c + Vec2::new(4.5, 3.0)], stroke);
    painter.line_segment([c + Vec2::new(4.5, 3.0), c + Vec2::new(1.0, 3.0)], stroke);
}

fn icon_pencil(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.5_f32, color);
    painter.line_segment([c + Vec2::new(-4.0, 4.0), c + Vec2::new(3.0, -3.0)], stroke);
    painter.line_segment([c + Vec2::new(1.5, -4.5), c + Vec2::new(4.5, -1.5)], stroke);
}

fn icon_check(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.7_f32, color);
    painter.line_segment([c + Vec2::new(-4.0, 0.0), c + Vec2::new(-1.0, 3.0)], stroke);
    painter.line_segment([c + Vec2::new(-1.0, 3.0), c + Vec2::new(4.5, -3.5)], stroke);
}

fn icon_cross(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.6_f32, color);
    painter.line_segment([c + Vec2::new(-3.5, -3.5), c + Vec2::new(3.5, 3.5)], stroke);
    painter.line_segment([c + Vec2::new(-3.5, 3.5), c + Vec2::new(3.5, -3.5)], stroke);
}

fn icon_machine_local(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    painter.rect_stroke(
        egui::Rect::from_min_max(c + Vec2::new(-6.0, -5.0), c + Vec2::new(6.0, 2.5)),
        egui::CornerRadius::same(1),
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.line_segment([c + Vec2::new(0.0, 2.5), c + Vec2::new(0.0, 4.5)], stroke);
    painter.line_segment([c + Vec2::new(-3.0, 4.5), c + Vec2::new(3.0, 4.5)], stroke);
}

fn icon_machine_remote(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    painter.rect_stroke(
        egui::Rect::from_min_max(c + Vec2::new(-6.0, -5.5), c + Vec2::new(6.0, -1.0)),
        egui::CornerRadius::same(1),
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.rect_stroke(
        egui::Rect::from_min_max(c + Vec2::new(-6.0, 1.0), c + Vec2::new(6.0, 5.5)),
        egui::CornerRadius::same(1),
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.circle_filled(c + Vec2::new(-3.5, -3.2), 0.9, color);
    painter.circle_filled(c + Vec2::new(-3.5, 3.2), 0.9, color);
}

fn icon_expand(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    painter.rect_stroke(
        egui::Rect::from_center_size(c, Vec2::new(12.0, 10.0)),
        egui::CornerRadius::same(2),
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.line_segment([c + Vec2::new(-1.5, 0.0), c + Vec2::new(-4.5, 0.0)], stroke);
    painter.line_segment([c + Vec2::new(1.5, 0.0), c + Vec2::new(4.5, 0.0)], stroke);
}

fn icon_trash(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    painter.line_segment(
        [c + Vec2::new(-5.5, -3.4), c + Vec2::new(5.5, -3.4)],
        stroke,
    );
    painter.line_segment(
        [c + Vec2::new(-2.0, -5.4), c + Vec2::new(2.0, -5.4)],
        stroke,
    );
    painter.line_segment(
        [c + Vec2::new(-2.0, -5.4), c + Vec2::new(-1.4, -3.4)],
        stroke,
    );
    painter.line_segment([c + Vec2::new(2.0, -5.4), c + Vec2::new(1.4, -3.4)], stroke);
    painter.rect_stroke(
        egui::Rect::from_min_max(c + Vec2::new(-3.8, -2.2), c + Vec2::new(3.8, 5.2)),
        egui::CornerRadius::same(2),
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.line_segment([c + Vec2::new(-1.2, 0.0), c + Vec2::new(-1.2, 3.2)], stroke);
    painter.line_segment([c + Vec2::new(1.2, 0.0), c + Vec2::new(1.2, 3.2)], stroke);
}

fn icon_move(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    painter.rect_stroke(
        egui::Rect::from_center_size(c, Vec2::new(12.0, 10.0)),
        egui::CornerRadius::same(2),
        stroke,
        egui::StrokeKind::Inside,
    );
    let arrow = Stroke::new(1.5_f32, color);
    painter.line_segment([c + Vec2::new(-3.0, 0.0), c + Vec2::new(3.0, 0.0)], arrow);
    painter.line_segment([c + Vec2::new(1.2, -1.8), c + Vec2::new(3.0, 0.0)], arrow);
    painter.line_segment([c + Vec2::new(1.2, 1.8), c + Vec2::new(3.0, 0.0)], arrow);
}

fn icon_key(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    painter.circle_stroke(c + Vec2::new(-3.0, 0.0), 2.8, stroke);
    painter.line_segment([c + Vec2::new(-0.2, 0.0), c + Vec2::new(5.4, 0.0)], stroke);
    painter.line_segment([c + Vec2::new(3.2, 0.0), c + Vec2::new(3.2, 2.0)], stroke);
    painter.line_segment([c + Vec2::new(5.0, 0.0), c + Vec2::new(5.0, 1.6)], stroke);
}

fn modal_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(app_color(24, 24, 24))
        .stroke(Stroke::new(1.0_f32, app_color(54, 54, 54)))
        .corner_radius(14)
        .shadow(egui::epaint::Shadow {
            offset: [0, 12],
            blur: 40,
            spread: 0,
            color: Color32::from_black_alpha(140),
        })
        .inner_margin(egui::Margin::same(20))
}

fn soft_danger_bg() -> Color32 {
    if LIGHT_THEME.load(Ordering::Relaxed) {
        Color32::from_rgb(254, 226, 226)
    } else {
        Color32::from_rgb(48, 26, 26)
    }
}

fn soft_info_bg() -> Color32 {
    if LIGHT_THEME.load(Ordering::Relaxed) {
        Color32::from_rgb(219, 234, 254)
    } else {
        Color32::from_rgb(25, 34, 47)
    }
}

fn soft_amber_bg() -> Color32 {
    if LIGHT_THEME.load(Ordering::Relaxed) {
        Color32::from_rgb(254, 243, 199)
    } else {
        Color32::from_rgb(46, 35, 20)
    }
}

fn modal_header(
    ui: &mut egui::Ui,
    icon: fn(&egui::Painter, egui::Pos2, Color32),
    title: &str,
    subtitle: &str,
    badge_bg: Color32,
    icon_color: Color32,
) {
    ui.horizontal(|ui| {
        let (badge_rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), egui::Sense::hover());
        ui.painter()
            .rect_filled(badge_rect, egui::CornerRadius::same(11), badge_bg);
        icon(ui.painter(), badge_rect.center(), icon_color);
        ui.add_space(8.0);
        ui.vertical(|ui| {
            ui.label(
                RichText::new(title)
                    .size(15.0)
                    .strong()
                    .color(app_color(237, 237, 237)),
            );
            ui.add_space(1.0);
            ui.add(
                egui::Label::new(
                    RichText::new(subtitle)
                        .size(11.0)
                        .color(app_color(150, 150, 150)),
                )
                .truncate(),
            );
        });
    });
}

fn dialog_info_card(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(app_color(17, 17, 17))
        .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
}

fn dialog_separator(ui: &mut egui::Ui) {
    let (sep_rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().hline(
        sep_rect.x_range(),
        sep_rect.min.y,
        Stroke::new(1.0_f32, app_color(38, 38, 38)),
    );
}

fn dialog_cancel_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(
            RichText::new(label)
                .size(12.0)
                .color(app_color(220, 220, 220)),
        )
        .fill(app_color(30, 30, 30))
        .stroke(Stroke::new(1.0_f32, app_color(54, 54, 54)))
        .corner_radius(8)
        .min_size(Vec2::new(88.0, 32.0)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn dialog_primary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).strong().color(app_color(35, 35, 35)))
            .fill(app_color(210, 210, 210))
            .stroke(Stroke::NONE)
            .corner_radius(8)
            .min_size(Vec2::new(104.0, 32.0)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn dialog_danger_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let fill = if LIGHT_THEME.load(Ordering::Relaxed) {
        Color32::from_rgb(220, 38, 38)
    } else {
        Color32::from_rgb(185, 48, 42)
    };
    ui.add(
        egui::Button::new(
            RichText::new(label)
                .strong()
                .color(Color32::from_rgb(255, 255, 255)),
        )
        .fill(fill)
        .stroke(Stroke::NONE)
        .corner_radius(8)
        .min_size(Vec2::new(104.0, 32.0)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let mut left = a.chars().peekable();
    let mut right = b.chars().peekable();
    loop {
        match (left.peek(), right.peek()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(l), Some(r)) => {
                if l.is_ascii_digit() && r.is_ascii_digit() {
                    let mut left_number = String::new();
                    while let Some(c) = left.peek() {
                        if c.is_ascii_digit() {
                            left_number.push(*c);
                            left.next();
                        } else {
                            break;
                        }
                    }
                    let mut right_number = String::new();
                    while let Some(c) = right.peek() {
                        if c.is_ascii_digit() {
                            right_number.push(*c);
                            right.next();
                        } else {
                            break;
                        }
                    }
                    let ordering = left_number
                        .parse::<u128>()
                        .unwrap_or_default()
                        .cmp(&right_number.parse::<u128>().unwrap_or_default());
                    if ordering != std::cmp::Ordering::Equal {
                        return ordering;
                    }
                } else {
                    let ordering = l.to_lowercase().cmp(r.to_lowercase());
                    if ordering != std::cmp::Ordering::Equal {
                        return ordering;
                    }
                    left.next();
                    right.next();
                }
            }
        }
    }
}

fn format_file_modified(modified: Option<u64>) -> String {
    modified
        .and_then(|seconds| chrono::DateTime::from_timestamp(seconds as i64, 0))
        .map(|date| date.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "—".into())
}

fn draw_file_pane(
    ui: &mut egui::Ui,
    explorer: &mut FileExplorerUi,
    remote: bool,
    active: bool,
    reveal_ips: bool,
) -> FilePaneActions {
    let mut actions = FilePaneActions::default();
    let profile_name = explorer.profile.name.clone();
    let endpoint = format!(
        "{}@{}:{}",
        explorer.profile.username,
        mask_ip_text(&explorer.profile.hostname, reveal_ips),
        explorer.profile.port
    );
    let loaded_path = if remote {
        explorer.remote_loaded_path.clone()
    } else {
        explorer.local_loaded_path.clone()
    };
    let path = if remote {
        &mut explorer.remote_path
    } else {
        &mut explorer.local_path
    };
    let entries = if remote {
        &explorer.remote_entries
    } else {
        &explorer.local_entries
    };
    let selected = if remote {
        &mut explorer.remote_selected
    } else {
        &mut explorer.local_selected
    };
    let sort = if remote {
        &mut explorer.remote_sort
    } else {
        &mut explorer.local_sort
    };
    let error = if remote {
        explorer.remote_error.as_deref()
    } else {
        explorer.local_error.as_deref()
    };
    let loading = if remote {
        explorer.loading_remote
    } else {
        explorer.loading_local
    };
    let filter = if remote {
        &mut explorer.remote_filter
    } else {
        &mut explorer.local_filter
    };
    let filter_open = if remote {
        &mut explorer.remote_filter_open
    } else {
        &mut explorer.local_filter_open
    };
    let show_hidden = if remote {
        explorer.remote_show_hidden
    } else {
        explorer.local_show_hidden
    };
    let edit_path = if remote {
        &mut explorer.remote_edit_path
    } else {
        &mut explorer.local_edit_path
    };
    let rename = if remote {
        &mut explorer.remote_rename
    } else {
        &mut explorer.local_rename
    };
    let (history, history_pos) = if remote {
        (
            &mut explorer.remote_history,
            &mut explorer.remote_history_pos,
        )
    } else {
        (&mut explorer.local_history, &mut explorer.local_history_pos)
    };
    let vertical_split = explorer.vertical_split;
    macro_rules! navigate_to {
        ($new:expr) => {{
            let previous = PathBuf::from(path.as_str());
            *path = $new.to_string_lossy().into_owned();
            if !previous.as_os_str().is_empty() {
                push_path_history(history, history_pos, previous);
            }
            actions.refresh = true;
            actions.activated = true;
        }};
    }

    const ROW_H: f32 = 26.0;
    const PAD: f32 = 10.0;
    const ICON_COL: f32 = 26.0;
    const SIZE_W: f32 = 64.0;
    const MOD_W: f32 = 96.0;
    const COL_GAP: f32 = 12.0;
    let muted = app_color(140, 140, 140);
    let bright = app_color(237, 237, 237);

    if active && ui.ctx().memory(|memory| memory.focused()).is_none() {
        if ui.input(|input| input.key_pressed(egui::Key::F) && input.modifiers.command) {
            *filter_open = true;
        }
        if ui.input(|input| input.key_pressed(egui::Key::L) && input.modifiers.command) {
            *edit_path = true;
        }
    }

    let border = if active {
        app_color(64, 64, 64)
    } else {
        app_color(38, 38, 38)
    };
    egui::Frame::new()
        .fill(app_color(21, 21, 21))
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(10)
        .show(ui, |ui| {
            // ===== panel header =====
            let (header_rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), egui::Sense::hover());
            let painter = ui.painter();
            let icon_center = header_rect.left_center() + Vec2::new(16.0, 0.0);
            if remote {
                icon_machine_remote(painter, icon_center, app_color(125, 175, 225));
            } else {
                icon_machine_local(painter, icon_center, app_color(135, 200, 160));
            }
            let title = if remote {
                profile_name.clone()
            } else {
                "Local".to_owned()
            };
            let title_color = if remote {
                app_color(170, 170, 170)
            } else {
                bright
            };
            let galley = ui.fonts(|fonts| {
                fonts.layout_no_wrap(title, egui::FontId::monospace(12.5), Color32::WHITE)
            });
            let title_width = galley.rect.size().x;
            let title_height = galley.rect.size().y;
            painter.galley_with_override_text_color(
                header_rect.left_center() + Vec2::new(30.0, -title_height / 2.0),
                galley,
                title_color,
            );
            let dot_color = if loading {
                app_color(245, 190, 90)
            } else if error.is_some() {
                app_color(240, 110, 100)
            } else {
                app_color(90, 215, 160)
            };
            let dot_center =
                header_rect.left_center() + Vec2::new(36.0 + title_width, 0.0);
            painter.circle_filled(dot_center, 3.0, dot_color);
            let title_rect = egui::Rect::from_min_size(
                header_rect.left_top() + Vec2::new(26.0, 0.0),
                Vec2::new(title_width + 26.0, 38.0),
            );
            ui.interact(title_rect, ui.id().with("pane_title"), egui::Sense::hover())
                .on_hover_text(if remote {
                    format!("{profile_name} · {endpoint}")
                } else {
                    "This computer".to_owned()
                });
            let can_back = *history_pos > 0 && !history.is_empty();
            let can_forward = *history_pos + 1 < history.len();
            let at_root = Path::new(path.as_str()).parent().is_none();
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(header_rect), |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, "collapse", "Collapse panel", true, icon_collapse) {
                        actions.collapse = Some(remote);
                    }
                    if icon_button(
                        ui,
                        "split",
                        if vertical_split {
                            "Split side by side"
                        } else {
                            "Split stacked"
                        },
                        true,
                        if vertical_split {
                            icon_split_v
                        } else {
                            icon_split_h
                        },
                    ) {
                        actions.toggle_orientation = true;
                    }
                    ui.add_space(6.0);
                    if remote {
                        if icon_button(
                            ui,
                            "transfer",
                            "Download selection to this computer",
                            !selected.is_empty(),
                            icon_download,
                        ) {
                            actions.download_selected = true;
                        }
                    } else if icon_button(
                        ui,
                        "transfer",
                        "Upload selection to the remote server",
                        !selected.is_empty(),
                        icon_upload,
                    ) {
                        actions.upload_selected = true;
                    }
                    ui.add_space(6.0);
                    if icon_button(ui, "search", "Filter files (⌘F)", true, icon_search) {
                        *filter_open = !*filter_open;
                    }
                    if icon_button(
                        ui,
                        "hidden",
                        if show_hidden {
                            "Hide dotfiles"
                        } else {
                            "Show dotfiles"
                        },
                        true,
                        if show_hidden { icon_eye } else { icon_eye_off },
                    ) {
                        actions.toggle_hidden = true;
                    }
                    if icon_button(
                        ui,
                        "new_folder",
                        "New folder (⌘⇧N)",
                        true,
                        icon_folder_plus,
                    ) {
                        actions.new_folder = true;
                    }
                    ui.add_space(6.0);
                    if icon_button(ui, "refresh", "Refresh (⌘R)", true, icon_refresh) {
                        actions.refresh = true;
                    }
                    if icon_button(ui, "home", "Home directory", true, icon_home) {
                        if remote {
                            navigate_to!(PathBuf::from(""));
                        } else if let Some(home) = std::env::var_os("HOME") {
                            navigate_to!(PathBuf::from(home));
                        }
                    }
                    if icon_button(ui, "parent", "Parent directory (Alt+↑)", !at_root, icon_arrow_up)
                    {
                        if let Some(parent) = Path::new(path.as_str()).parent() {
                            if !path.as_str().is_empty() {
                                navigate_to!(parent.to_path_buf());
                            }
                        }
                    }
                    ui.add_space(6.0);
                    if icon_button(
                        ui,
                        "forward",
                        "Forward (Alt+→)",
                        can_forward,
                        icon_chevron_right,
                    ) {
                        *history_pos += 1;
                        if let Some(target) = history.get(*history_pos) {
                            *path = target.to_string_lossy().into_owned();
                            actions.refresh = true;
                        }
                    }
                    if icon_button(ui, "back", "Back (Alt+←)", can_back, icon_chevron_left)
                        && *history_pos > 0
                    {
                        *history_pos -= 1;
                        if let Some(target) = history.get(*history_pos) {
                            *path = target.to_string_lossy().into_owned();
                            actions.refresh = true;
                        }
                    }
                });
            });

            // ===== breadcrumb / address bar =====
            let (crumb_rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), egui::Sense::hover());
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(crumb_rect), |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(PAD);
                    if *edit_path {
                        let mut buffer = path.clone();
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut buffer)
                                .hint_text(RichText::new("Absolute path…").color(placeholder_color()))
                                .font(egui::TextStyle::Monospace)
                                .desired_width(ui.available_width() - 72.0),
                        );
                        if !response.has_focus() {
                            response.request_focus();
                        }
                        let escape =
                            ui.input(|input| input.key_pressed(egui::Key::Escape))
                                && response.has_focus();
                        let enter = response.has_focus()
                            && ui.input(|input| input.key_pressed(egui::Key::Enter));
                        let confirmed = icon_button(ui, "path_apply", "Apply path", true, icon_check);
                        let cancelled = icon_button(ui, "path_cancel", "Cancel", true, icon_cross);
                        if escape || cancelled {
                            *edit_path = false;
                        } else if (enter || confirmed || response.lost_focus())
                            && !buffer.trim().is_empty()
                        {
                            let candidate = PathBuf::from(buffer.trim());
                            if candidate.is_absolute() && candidate != Path::new(path.as_str()) {
                                navigate_to!(candidate);
                            }
                            *edit_path = false;
                        }
                    } else {
                        let parts: Vec<(String, PathBuf)> = {
                            let mut accumulated = PathBuf::new();
                            Path::new(path.as_str())
                                .components()
                                .map(|component| {
                                    accumulated.push(component.as_os_str());
                                    (
                                        component.as_os_str().to_string_lossy().into_owned(),
                                        accumulated.clone(),
                                    )
                                })
                                .collect()
                        };
                        if path.is_empty() {
                            ui.label(
                                RichText::new(if remote {
                                    "Connecting to the remote home directory…"
                                } else {
                                    "No path"
                                })
                                .monospace()
                                .size(11.0)
                                .color(muted),
                            );
                        } else {
                            let truncated = parts.len() > 5;
                            let display: Vec<Option<usize>> = if truncated {
                                vec![
                                    Some(0),
                                    None,
                                    Some(parts.len() - 2),
                                    Some(parts.len() - 1),
                                ]
                            } else {
                                (0..parts.len()).map(Some).collect()
                            };
                            for (position, slot) in display.iter().enumerate() {
                                if position > 0 {
                                    ui.label(
                                        RichText::new("›")
                                            .size(12.0)
                                            .color(app_color(100, 100, 100)),
                                    );
                                }
                                match slot {
                                    None => {
                                        ui.menu_button("…", |menu| {
                                            for (_index, (part_name, part_target)) in parts
                                                .iter()
                                                .enumerate()
                                                .skip(1)
                                                .take(parts.len().saturating_sub(3))
                                            {
                                                if menu
                                                    .selectable_label(false, part_name.clone())
                                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                    .clicked()
                                                {
                                                    navigate_to!(part_target.clone());
                                                    menu.close_menu();
                                                }
                                            }
                                        });
                                    }
                                    Some(index) => {
                                        let (part, target) = &parts[*index];
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(if part == "/" {
                                                        "root".to_owned()
                                                    } else {
                                                        part.clone()
                                                    })
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(muted),
                                                )
                                                .frame(false),
                                            )
                                            .on_hover_text(target.to_string_lossy().to_string())
                                            .clicked()
                                            && *target != Path::new(path.as_str())
                                        {
                                            navigate_to!(target.clone());
                                        }
                                    }
                                }
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_button(
                                ui,
                                "path_edit",
                                "Edit path (⌘L)",
                                true,
                                icon_pencil,
                            ) {
                                *edit_path = true;
                            }
                            if icon_button(ui, "path_copy", "Copy path", true, icon_copy) {
                                ui.ctx().copy_text(path.clone());
                            }
                        });
                    }
                });
            });

            // ===== filter row =====
            if *filter_open {
                let (filter_rect, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), 28.0),
                    egui::Sense::hover(),
                );
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(filter_rect), |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(PAD);
                        let response = ui.add(
                            egui::TextEdit::singleline(filter)
                                .hint_text(RichText::new("Filter files…").color(placeholder_color()))
                                .font(egui::TextStyle::Monospace)
                                .desired_width(ui.available_width() - 52.0),
                        );
                        if !response.has_focus() {
                            response.request_focus();
                        }
                        if ui.input(|input| input.key_pressed(egui::Key::Escape))
                            && response.has_focus()
                        {
                            *filter_open = false;
                        }
                        if icon_button(ui, "filter_close", "Close filter", true, icon_cross) {
                            filter.clear();
                            *filter_open = false;
                        }
                    });
                });
            }

            // ===== visible + sorted entries =====
            let filter_lower = filter.trim().to_lowercase();
            let mut visible: Vec<&files::Entry> = entries
                .iter()
                .filter(|entry| show_hidden || !entry.name.starts_with('.'))
                .filter(|entry| {
                    filter_lower.is_empty()
                        || entry.name.to_lowercase().contains(&filter_lower)
                })
                .collect();
            visible.sort_by(|a, b| {
                let folders = b.is_dir.cmp(&a.is_dir);
                let ordering = match sort.column {
                    FileSortColumn::Name => natural_cmp(&a.name, &b.name),
                    FileSortColumn::Size => a.size.cmp(&b.size),
                    FileSortColumn::Modified => a.modified.cmp(&b.modified),
                };
                folders.then(if sort.descending {
                    ordering.reverse()
                } else {
                    ordering
                })
            });

            let anchor = if remote {
                &mut explorer.remote_anchor
            } else {
                &mut explorer.local_anchor
            };

            // ===== column header =====
            let (columns_rect, _) = ui.allocate_exact_size(
                Vec2::new(ui.available_width(), 24.0),
                egui::Sense::hover(),
            );
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(columns_rect), |ui| {
                // Reserve the same scrollbar gutter the file list reserves so the
                // header columns line up with the rows inside the ScrollArea.
                let gutter = ui.spacing().scroll.allocated_width();
                let width = (ui.available_width() - gutter).max(0.0);
                let name_width = (width - PAD * 2.0 - ICON_COL - SIZE_W - MOD_W - COL_GAP * 2.0)
                    .max(40.0);
                // Mirror the row layout exactly: [icon][name][size][modified],
                // so every column edges up with the rows below.
                ui.horizontal(|ui| {
                    // Leading icon-column spacer (rows draw the file icon here).
                    ui.allocate_exact_size(Vec2::new(ICON_COL, 24.0), egui::Sense::hover());
                    let name_label = if sort.column == FileSortColumn::Name {
                        format!("Name{}", if sort.descending { " ↓" } else { " ↑" })
                    } else {
                        "Name".to_owned()
                    };
                    let (name_rect, name_response) = ui.allocate_exact_size(
                        Vec2::new(name_width, 24.0),
                        egui::Sense::click(),
                    );
                    let name_response =
                        name_response.on_hover_cursor(egui::CursorIcon::PointingHand);
                    ui.painter().text(
                        name_rect.left_center() + Vec2::new(4.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        name_label,
                        egui::FontId::monospace(10.5),
                        if sort.column == FileSortColumn::Name {
                            app_color(208, 208, 208)
                        } else {
                            muted
                        },
                    );
                    if name_response.clicked() {
                        if sort.column == FileSortColumn::Name {
                            sort.descending = !sort.descending;
                        } else {
                            sort.column = FileSortColumn::Name;
                            sort.descending = false;
                        }
                    }
                    let size_label = if sort.column == FileSortColumn::Size {
                        format!("Size{}", if sort.descending { " ↓" } else { " ↑" })
                    } else {
                        "Size".to_owned()
                    };
                    let (size_rect, size_response) =
                        ui.allocate_exact_size(Vec2::new(SIZE_W, 24.0), egui::Sense::click());
                    let size_response =
                        size_response.on_hover_cursor(egui::CursorIcon::PointingHand);
                    ui.painter().text(
                        size_rect.right_center() - Vec2::new(6.0, 0.0),
                        egui::Align2::RIGHT_CENTER,
                        size_label,
                        egui::FontId::monospace(10.5),
                        if sort.column == FileSortColumn::Size {
                            app_color(208, 208, 208)
                        } else {
                            muted
                        },
                    );
                    if size_response.clicked() {
                        if sort.column == FileSortColumn::Size {
                            sort.descending = !sort.descending;
                        } else {
                            sort.column = FileSortColumn::Size;
                            sort.descending = false;
                        }
                    }
                    let modified_label = if sort.column == FileSortColumn::Modified {
                        format!("Modified{}", if sort.descending { " ↓" } else { " ↑" })
                    } else {
                        "Modified".to_owned()
                    };
                    let (modified_rect, modified_response) =
                        ui.allocate_exact_size(Vec2::new(MOD_W, 24.0), egui::Sense::click());
                    let modified_response =
                        modified_response.on_hover_cursor(egui::CursorIcon::PointingHand);
                    ui.painter().text(
                        modified_rect.right_center() - Vec2::new(6.0, 0.0),
                        egui::Align2::RIGHT_CENTER,
                        modified_label,
                        egui::FontId::monospace(10.5),
                        if sort.column == FileSortColumn::Modified {
                            app_color(208, 208, 208)
                        } else {
                            muted
                        },
                    );
                    if modified_response.clicked() {
                        if sort.column == FileSortColumn::Modified {
                            sort.descending = !sort.descending;
                        } else {
                            sort.column = FileSortColumn::Modified;
                            sort.descending = false;
                        }
                    }
                });
            });
            ui.painter().hline(
                ui.max_rect().x_range(),
                ui.cursor().min.y - 3.0,
                Stroke::new(1.0_f32, app_color(38, 38, 38)),
            );

            // ===== file list =====
            let list_height = (ui.available_height() - 26.0).max(90.0);
            ui.scope(|ui| {
                ui.style_mut().visuals.selection.bg_fill = app_color(38, 41, 48);
                let navigating = loaded_path.as_deref() != Some(path.as_str());
                if loading && (entries.is_empty() || (remote && navigating)) {
                    ui.vertical_centered(|ui| {
                        ui.add_space(28.0);
                        loading_dots_horizontal(ui, app_color(160, 160, 160));
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(if remote && path.is_empty() {
                                "Connecting to server…"
                            } else {
                                "Loading folder…"
                            })
                            .monospace()
                            .size(11.5)
                            .color(muted),
                        );
                    });
                } else if let Some(error_message) = error {
                    let masked_error = mask_ip_text(error_message, reveal_ips);
                    ui.vertical_centered(|ui| {
                        ui.add_space(24.0);
                        ui.label(
                            RichText::new(masked_error.chars().take(80).collect::<String>())
                                .monospace()
                                .size(11.0)
                                .color(app_color(238, 128, 118)),
                        )
                        .on_hover_text(masked_error);
                        ui.add_space(10.0);
                        if ui.button("Retry").clicked() {
                            actions.refresh = true;
                        }
                    });
                } else if visible.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(28.0);
                        ui.label(
                            RichText::new(if filter_lower.is_empty() {
                                "This folder is empty"
                            } else {
                                "No matches for the current filter"
                            })
                            .monospace()
                            .size(11.5)
                            .color(muted),
                        );
                    });
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt(if remote {
                            "explorer-remote-list"
                        } else {
                            "explorer-local-list"
                        })
                        // Always reserve the scrollbar gutter so the column header
                        // (which reserves the same gutter) stays aligned with the
                        // rows whether or not the list currently overflows.
                        .scroll_bar_visibility(
                            egui::containers::scroll_area::ScrollBarVisibility::AlwaysVisible,
                        )
                        .max_height(list_height)
                        .show_rows(ui, ROW_H, visible.len(), |ui, row_indices| {
                            for row_index in row_indices.clone() {
                                if row_index >= visible.len() {
                                    continue;
                                }
                                let entry = visible[row_index];
                                let is_selected = selected.contains(&entry.path);
                                let (row_rect, _) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), ROW_H),
                                    egui::Sense::hover(),
                                );
                                let row_hovered = ui.rect_contains_pointer(row_rect);
                                if row_hovered && !is_selected {
                                    ui.painter().rect_filled(
                                        row_rect,
                                        egui::CornerRadius::same(4),
                                        app_color(23, 24, 28),
                                    );
                                }
                                let row_click_id =
                                    ui.id().with(("explorer-row", remote, entry.path.clone()));
                                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(row_rect), |row_ui| {
                                    let (row, dropped) = row_ui.dnd_drop_zone::<FileDragPayload, _>(
                                        egui::Frame::new().inner_margin(egui::Margin::same(0)),
                                        |zone_ui| {
                                            zone_ui
                                                .horizontal(|drag_ui| {
                                                                drag_ui.style_mut().wrap_mode =
                                                                    Some(egui::TextWrapMode::Truncate);
                                                                let width =
                                                                    drag_ui.available_width();
                                                                let name_width = (width
                                                                    - PAD * 2.0
                                                                    - ICON_COL
                                                                    - SIZE_W
                                                                    - MOD_W
                                                                    - COL_GAP * 2.0)
                                                                    .max(40.0);
                                                                let (icon_alloc, _) = drag_ui
                                                                    .allocate_exact_size(
                                                                        Vec2::new(ICON_COL, ROW_H),
                                                                        egui::Sense::hover(),
                                                                    );
                                                                paint_file_icon(
                                                                    drag_ui.painter(),
                                                                    egui::Rect::from_center_size(
                                                                        icon_alloc.center(),
                                                                        Vec2::splat(16.0),
                                                                    ),
                                                                    entry,
                                                                );
                                                                let renaming_here = rename
                                                                    .as_ref()
                                                                    .is_some_and(
                                                                        |(path, _)| {
                                                                            *path == entry.path
                                                                        },
                                                                    );
                                                                let response = if renaming_here {
                                                                    let text = rename
                                                                        .as_mut()
                                                                        .map(|slot| &mut slot.1)
                                                                        .unwrap();
                                                                    drag_ui.add_sized(
                                                                        Vec2::new(
                                                                            name_width,
                                                                            ROW_H - 2.0,
                                                                        ),
                                                                        egui::TextEdit::singleline(text).font(egui::TextStyle::Monospace)
                                                                        .desired_width(
                                                                            name_width,
                                                                        ),
                                                                    )
                                                                } else {
                                                                    // Draw the name ourselves, left-aligned.
                                                                    // `add_sized` centers widgets in the
                                                                    // allocated rect, which made rows look
                                                                    // floating mid-column.
                                                                    let (name_rect, name_response) =
                                                                        drag_ui.allocate_exact_size(
                                                                            Vec2::new(
                                                                                name_width, ROW_H,
                                                                            ),
                                                                            egui::Sense::click(),
                                                                        );
                                                                    let visuals = drag_ui
                                                                        .style()
                                                                        .interact_selectable(
                                                                            &name_response,
                                                                            is_selected,
                                                                        );
                                                                    if is_selected
                                                                        || row_hovered
                                                                        || name_response.highlighted()
                                                                        || name_response.has_focus()
                                                                    {
                                                                        let rect = name_rect
                                                                            .expand(visuals.expansion);
                                                                        drag_ui.painter().rect(
                                                                            rect,
                                                                            visuals.corner_radius,
                                                                            visuals.weak_bg_fill,
                                                                            visuals.bg_stroke,
                                                                            egui::StrokeKind::Inside,
                                                                        );
                                                                    }
                                                                    let pad = drag_ui
                                                                        .spacing()
                                                                        .button_padding
                                                                        .x;
                                                                    let text: egui::WidgetText =
                                                                        RichText::new(&entry.name)
                                                                            .monospace()
                                                                            .size(12.0)
                                                                            .into();
                                                                    let galley = text.into_galley(
                                                                        drag_ui,
                                                                        Some(egui::TextWrapMode::Truncate),
                                                                        (name_width - pad * 2.0)
                                                                            .max(0.0),
                                                                        egui::TextStyle::Button,
                                                                    );
                                                                    let painter = drag_ui
                                                                        .painter()
                                                                        .with_clip_rect(name_rect);
                                                                    painter.galley_with_override_text_color(
                                                                        egui::pos2(
                                                                            name_rect.left() + pad,
                                                                            name_rect.center().y
                                                                                - galley.size().y
                                                                                    * 0.5,
                                                                        ),
                                                                        galley,
                                                                        visuals.text_color(),
                                                                    );
                                                                    name_response
                                                                };
                                                                if !renaming_here && response.hovered() {
                                                                    drag_ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                                                }
                                                                let (size_alloc, _) = drag_ui
                                                                    .allocate_exact_size(
                                                                        Vec2::new(SIZE_W, ROW_H),
                                                                        egui::Sense::hover(),
                                                                    );
                                                                drag_ui.painter().text(
                                                                    size_alloc.right_center()
                                                                        - Vec2::new(6.0, 0.0),
                                                                    egui::Align2::RIGHT_CENTER,
                                                                    if entry.is_dir {
                                                                        "—".to_owned()
                                                                    } else {
                                                                        format_file_size(entry.size)
                                                                    },
                                                                    egui::FontId::monospace(10.5),
                                                                    muted,
                                                                );
                                                                let (modified_alloc, _) = drag_ui
                                                                    .allocate_exact_size(
                                                                        Vec2::new(MOD_W, ROW_H),
                                                                        egui::Sense::hover(),
                                                                    );
                                                                drag_ui.painter().text(
                                                                    modified_alloc.right_center()
                                                                        - Vec2::new(6.0, 0.0),
                                                                    egui::Align2::RIGHT_CENTER,
                                                                    format_file_modified(entry.modified),
                                                                    egui::FontId::monospace(10.5),
                                                                    muted,
                                                                );
                                                                response
                                                })
                                                .inner
                                        },
                                    );
                                    let name_response = row.inner;
                                    let renaming_here = rename
                                        .as_ref()
                                        .is_some_and(|(path, _)| *path == entry.path);
                                    let response = if renaming_here {
                                        name_response
                                    } else {
                                        // Make the entire row clickable so selecting and
                                        // double-clicking work on the icon, name, size, and
                                        // modified columns alike. Drags only start once the
                                        // pointer actually moves; a plain press must never
                                        // re-anchor the row under the cursor.
                                        let response = row_ui
                                            .interact(
                                                row_rect,
                                                row_click_id,
                                                egui::Sense::click_and_drag(),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                                        if response.dragged() {
                                            egui::DragAndDrop::set_payload(
                                                row_ui.ctx(),
                                                FileDragPayload {
                                                    remote,
                                                    path: entry.path.clone(),
                                                },
                                            );
                                        }
                                        response
                                    };
                                    if let Some(payload) = dropped {
                                        if payload.remote != remote {
                                            actions.drops.push(FileDrop {
                                                payload: (*payload).clone(),
                                                target_remote: remote,
                                                target_dir: if entry.is_dir && !entry.is_symlink {
                                                    entry.path.clone()
                                                } else {
                                                    PathBuf::from(path.as_str())
                                                },
                                            });
                                        }
                                    }
                                    // rename commit / cancel
                                    if renaming_here {
                                        let escape = row_ui.input(|input| {
                                            input.key_pressed(egui::Key::Escape)
                                        });
                                        let enter = response.has_focus()
                                            && row_ui.input(|input| {
                                                input.key_pressed(egui::Key::Enter)
                                            });
                                        let lost = response.lost_focus();
                                        if escape {
                                            *rename = None;
                                        } else if enter || lost {
                                            let (committed, target) = rename.as_ref().map_or(
                                                (false, PathBuf::new()),
                                                |(_, text)| {
                                                    let trimmed = text.trim().to_owned();
                                                    (
                                                        !trimmed.is_empty() && trimmed != entry.name,
                                                        entry
                                                            .path
                                                            .parent()
                                                            .unwrap_or_else(|| Path::new("/"))
                                                            .join(trimmed),
                                                    )
                                                },
                                            );
                                            if committed {
                                                actions.rename_commit =
                                                    Some((entry.path.clone(), target));
                                            }
                                            *rename = None;
                                        }
                                    }
                                    if response.clicked() {
                                        actions.activated = true;
                                        response.request_focus();
                                        let modifiers = row_ui.input(|input| input.modifiers);
                                        if modifiers.shift {
                                            if let Some(anchor_path) = anchor.as_ref()
                                            {
                                                let start = visible
                                                    .iter()
                                                    .position(|item| &item.path == anchor_path);
                                                let end = visible
                                                    .iter()
                                                    .position(|item| item.path == entry.path);
                                                if let (Some(start), Some(end)) = (start, end) {
                                                    selected.clear();
                                                    for item in
                                                        &visible[start.min(end)..=start.max(end)]
                                                    {
                                                        selected.insert(item.path.clone());
                                                    }
                                                } else {
                                                    selected.insert(entry.path.clone());
                                                }
                                            } else {
                                                selected.insert(entry.path.clone());
                                            }
                                            anchor.replace(entry.path.clone());
                                        } else if modifiers.command || modifiers.ctrl {
                                            if is_selected {
                                                selected.remove(&entry.path);
                                            } else {
                                                selected.insert(entry.path.clone());
                                            }
                                            anchor.replace(entry.path.clone());
                                        } else {
                                            selected.clear();
                                            selected.insert(entry.path.clone());
                                            anchor.replace(entry.path.clone());
                                        }
                                    }
                                    if response.secondary_clicked() {
                                        actions.activated = true;
                                        if !is_selected {
                                            selected.clear();
                                            selected.insert(entry.path.clone());
                                            anchor.replace(entry.path.clone());
                                        }
                                    }
                                    if response.has_focus() {
                                        let (up, down, enter, f2, delete_key, select_all, alt_left, alt_right, alt_up, escape) =
                                            row_ui.input(|input| {
                                                (
                                                    input.key_pressed(egui::Key::ArrowUp),
                                                    input.key_pressed(egui::Key::ArrowDown),
                                                    input.key_pressed(egui::Key::Enter),
                                                    input.key_pressed(egui::Key::F2),
                                                    input.key_pressed(egui::Key::Delete),
                                                    input.key_pressed(egui::Key::A)
                                                        && input.modifiers.command,
                                                    input.key_pressed(egui::Key::ArrowLeft)
                                                        && input.modifiers.alt,
                                                    input.key_pressed(egui::Key::ArrowRight)
                                                        && input.modifiers.alt,
                                                    input.key_pressed(egui::Key::ArrowUp)
                                                        && input.modifiers.alt,
                                                    input.key_pressed(egui::Key::Escape),
                                                )
                                            });
                                        if f2 && selected.len() == 1 {
                                            if let Some(path) = selected.iter().next() {
                                                if let Some(name) = path.file_name() {
                                                    *rename = Some((
                                                        path.clone(),
                                                        name.to_string_lossy().into_owned(),
                                                    ));
                                                }
                                            }
                                        } else if delete_key && !selected.is_empty() {
                                            actions.delete = true;
                                        } else if select_all {
                                            selected.clear();
                                            for item in &visible {
                                                selected.insert(item.path.clone());
                                            }
                                        } else if alt_left {
                                            if !history.is_empty() && *history_pos > 0 {
                                                *history_pos -= 1;
                                                if let Some(target) = history.get(*history_pos) {
                                                    *path =
                                                        target.to_string_lossy().into_owned();
                                                    actions.refresh = true;
                                                }
                                            }
                                        } else if alt_right {
                                            if *history_pos + 1 < history.len() {
                                                *history_pos += 1;
                                                if let Some(target) = history.get(*history_pos) {
                                                    *path =
                                                        target.to_string_lossy().into_owned();
                                                    actions.refresh = true;
                                                }
                                            }
                                        } else if alt_up {
                                            if !path.as_str().is_empty() {
                                                if let Some(parent) =
                                                    Path::new(path.as_str()).parent()
                                                {
                                                    navigate_to!(parent.to_path_buf());
                                                }
                                            }
                                        } else if escape {
                                            selected.clear();
                                        } else if up || down {
                                            let current = visible
                                                .iter()
                                                .position(|item| selected.contains(&item.path))
                                                .unwrap_or(0);
                                            let next = if up {
                                                current.saturating_sub(1)
                                            } else {
                                                (current + 1).min(visible.len() - 1)
                                            };
                                            if let Some(item) = visible.get(next) {
                                                selected.clear();
                                                selected.insert(item.path.clone());
                                                anchor.replace(item.path.clone());
                                                actions.activated = true;
                                            }
                                        } else if enter {
                                            if let Some(item) = visible
                                                .iter()
                                                .find(|item| selected.contains(&item.path))
                                            {
                                                if item.is_dir && !item.is_symlink {
                                                    navigate_to!(item.path.clone());
                                                } else if remote {
                                                    actions.download_request =
                                                        Some((item.path.clone(), item.size));
                                                } else {
                                                    actions.reveal_request =
                                                        Some(item.path.clone());
                                                }
                                            }
                                        }
                                    }
                                    if response.double_clicked() {
                                        if entry.is_dir && !entry.is_symlink {
                                            navigate_to!(entry.path.clone());
                                        } else if remote {
                                            actions.download_request =
                                                Some((entry.path.clone(), entry.size));
                                        } else {
                                            actions.reveal_request = Some(entry.path.clone());
                                        }
                                    }
                                    let ctx = row_ui.ctx().clone();
                                    response.context_menu(|menu| {
                                        if entry.is_dir
                                            && !entry.is_symlink
                                            && menu.button("Open").clicked()
                                        {
                                            navigate_to!(entry.path.clone());
                                            menu.close_menu();
                                        }
                                        if !remote
                                            && menu
                                                .button(if cfg!(target_os = "macos") {
                                                    "Reveal in Finder"
                                                } else {
                                                    "Open Containing Folder"
                                                })
                                                .clicked()
                                        {
                                            reveal_in_file_manager(&entry.path);
                                            menu.close_menu();
                                        }
                                        menu.separator();
                                        if remote {
                                            if menu
                                                .button("Download to this computer")
                                                .clicked()
                                            {
                                                actions.download_selected =
                                                    !selected.is_empty();
                                                menu.close_menu();
                                            }
                                        } else if menu.button("Upload to remote server").clicked() {
                                            actions.upload_selected = !selected.is_empty();
                                            menu.close_menu();
                                        }
                                        if menu.button("Copy path").clicked() {
                                            ctx.copy_text(entry.path.to_string_lossy().to_string());
                                            menu.close_menu();
                                        }
                                        if menu.button("Copy name").clicked() {
                                            ctx.copy_text(entry.name.clone());
                                            menu.close_menu();
                                        }
                                        menu.separator();
                                        if menu.button("Rename… (F2)").clicked() {
                                            if selected.len() == 1 {
                                                *rename = Some((
                                                    entry.path.clone(),
                                                    entry.name.clone(),
                                                ));
                                            }
                                            menu.close_menu();
                                        }
                                        if menu.button("Move…").clicked() {
                                            actions.move_items = !selected.is_empty();
                                            menu.close_menu();
                                        }
                                        menu.separator();
                                        if menu
                                            .button(
                                                RichText::new("Delete…")
                                                    .color(app_color(240, 110, 100)),
                                            )
                                            .clicked()
                                        {
                                            actions.delete = !selected.is_empty();
                                            menu.close_menu();
                                        }
                                    });
                                });
                            }
                            // trailing drop area with its own context menu
                            let (empty_area, payload) = ui.dnd_drop_zone::<FileDragPayload, _>(
                                egui::Frame::new().inner_margin(egui::Margin::same(0)),
                                |drop_ui| {
                                    drop_ui.allocate_exact_size(
                                        Vec2::new(drop_ui.available_width(), 40.0),
                                        egui::Sense::click(),
                                    )
                                },
                            );
                            if let Some(payload) = payload {
                                if payload.remote != remote {
                                    actions.drops.push(FileDrop {
                                        payload: (*payload).clone(),
                                        target_remote: remote,
                                        target_dir: PathBuf::from(path.as_str()),
                                    });
                                }
                            }
                            empty_area.inner.1.context_menu(|menu| {
                                if menu.button("New Folder…").clicked() {
                                    actions.new_folder = true;
                                    menu.close_menu();
                                }
                                if menu.button("Refresh").clicked() {
                                    actions.refresh = true;
                                    menu.close_menu();
                                }
                            });
                        });
                }
            });

            // ===== status bar =====
            let (status_rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), egui::Sense::hover());
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(status_rect), |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(PAD);
                    ui.label(
                        RichText::new(format!("{} items", visible.len()))
                            .monospace()
                            .size(10.5)
                            .color(muted),
                    );
                    if !selected.is_empty() {
                        let total_size: u64 = entries
                            .iter()
                            .filter(|entry| selected.contains(&entry.path) && !entry.is_dir)
                            .map(|entry| entry.size)
                            .sum();
                        ui.label(
                            RichText::new(format!(
                                "·  {} selected · {}",
                                selected.len(),
                                format_file_size(total_size)
                            ))
                            .monospace()
                            .size(10.5)
                            .color(muted),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(error_message) = error {
                            let truncated: String = mask_ip_text(error_message, reveal_ips)
                                .chars()
                                .take(70)
                                .collect();
                            ui.label(
                                RichText::new(truncated)
                                    .monospace()
                                    .size(10.5)
                                    .color(app_color(238, 128, 118)),
                            );
                        } else if remote {
                            ui.label(
                                RichText::new(format!("SSH · {endpoint}"))
                                    .monospace()
                                    .size(10.5)
                                    .color(muted),
                            );
                        }
                    });
                });
            });
        });
    actions
}

fn loading_dots_horizontal(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(34.0, 18.0), egui::Sense::hover());
    let time = ui.input(|input| input.time);
    let painter = ui.painter();
    for index in 0..3 {
        let phase = time * 4.4 - index as f64 * 0.55;
        let pulse = ((phase.sin() * 0.5 + 0.5) as f32).clamp(0.0, 1.0);
        let alpha = 0.25 + 0.75 * pulse;
        let center = rect.center() + Vec2::new((index as f32 - 1.0) * 9.0, 0.0);
        painter.circle_filled(center, 2.2 + 0.4 * pulse, color.gamma_multiply(alpha));
    }
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(16));
}

fn icon_pin(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    let head = egui::Rect::from_min_max(c + Vec2::new(-4.0, -5.5), c + Vec2::new(4.0, -0.8));
    painter.rect_stroke(
        head,
        egui::CornerRadius::same(2),
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.line_segment(
        [c + Vec2::new(-5.2, -0.8), c + Vec2::new(5.2, -0.8)],
        stroke,
    );
    painter.line_segment([c + Vec2::new(0.0, -0.8), c + Vec2::new(0.0, 6.2)], stroke);
}

fn format_transfer_eta(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return "—".into();
    }
    let seconds = seconds as u64;
    if seconds >= 60 {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}
fn format_file_size(size: u64) -> String {
    if size < 1024 {
        format!("{size} B")
    } else if size < 1024 * 1024 {
        format!("{:.1} KB", size as f64 / 1024.0)
    } else if size < 1024 * 1024 * 1024 {
        format!("{:.1} MB", size as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.1} GB", size as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

fn fit_tab_widths(desired: &[f32], budget: f32, min_width: f32) -> Vec<f32> {
    let n = desired.len();
    if n == 0 {
        return Vec::new();
    }
    let total: f32 = desired.iter().sum();
    if total <= budget {
        return desired.to_vec();
    }
    if min_width * n as f32 >= budget {
        let equal = (budget / n as f32).max(0.0);
        return vec![equal; n];
    }
    // Find how much to shave off every tab above `min_width` so the total
    // equals the budget: width_i = max(min_width, desired_i - k).
    let mut lo = 0.0_f32;
    let mut hi = total;
    for _ in 0..24 {
        let mid = (lo + hi) * 0.5;
        let sum: f32 = desired.iter().map(|d| (d - mid).max(min_width)).sum();
        if sum > budget {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    desired.iter().map(|d| (d - hi).max(min_width)).collect()
}

fn tunnel_action_button(
    ui: &mut egui::Ui,
    action: TunnelAction,
    accent: Color32,
    enabled: bool,
) -> egui::Response {
    let response = ui.add_enabled(
        enabled,
        egui::Button::new("")
            .fill(app_color(26, 26, 26))
            .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
            .corner_radius(6)
            .min_size(Vec2::new(30.0, 28.0)),
    );
    let center = response.rect.center();
    let painter = ui.painter();
    let stroke = Stroke::new(1.7_f32, accent);
    match action {
        TunnelAction::Edit => {
            // Outlined pencil with a ferrule line near the eraser end.
            let pencil_stroke = Stroke::new(1.5_f32, accent);
            painter.add(egui::Shape::closed_line(
                vec![
                    center + Vec2::new(-4.6, 4.6),
                    center + Vec2::new(-0.56, 3.96),
                    center + Vec2::new(5.38, -1.98),
                    center + Vec2::new(1.98, -5.38),
                    center + Vec2::new(-3.96, 0.56),
                ],
                pencil_stroke,
            ));
            painter.line_segment(
                [
                    center + Vec2::new(0.85, -4.25),
                    center + Vec2::new(4.25, -0.85),
                ],
                Stroke::new(1.3_f32, accent),
            );
        }
        TunnelAction::Test => {
            // Activity pulse: a quick diagnostic check rather than a search glass.
            painter.add(egui::Shape::line(
                vec![
                    center + Vec2::new(-6.0, 0.5),
                    center + Vec2::new(-3.2, 0.5),
                    center + Vec2::new(-1.8, -4.2),
                    center + Vec2::new(0.6, 4.8),
                    center + Vec2::new(2.2, 0.5),
                    center + Vec2::new(6.0, 0.5),
                ],
                stroke,
            ));
        }
        TunnelAction::Connect => {
            painter.line_segment(
                [center + Vec2::new(-6.0, 0.0), center + Vec2::new(4.0, 0.0)],
                stroke,
            );
            painter.line_segment(
                [center + Vec2::new(0.0, -4.0), center + Vec2::new(4.0, 0.0)],
                stroke,
            );
            painter.line_segment(
                [center + Vec2::new(0.0, 4.0), center + Vec2::new(4.0, 0.0)],
                stroke,
            );
        }
        TunnelAction::Disconnect => {
            painter.circle_stroke(center, 6.0, stroke);
            painter.line_segment(
                [center + Vec2::new(0.0, -7.0), center + Vec2::new(0.0, 0.0)],
                Stroke::new(2.0_f32, accent),
            );
        }
        TunnelAction::Delete => {
            painter.line_segment(
                [
                    center + Vec2::new(-5.0, -3.0),
                    center + Vec2::new(5.0, -3.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + Vec2::new(-3.0, -5.0),
                    center + Vec2::new(3.0, -5.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + Vec2::new(-4.0, -2.0),
                    center + Vec2::new(-3.0, 5.0),
                ],
                stroke,
            );
            painter.line_segment(
                [center + Vec2::new(4.0, -2.0), center + Vec2::new(3.0, 5.0)],
                stroke,
            );
            painter.line_segment(
                [center + Vec2::new(-3.0, 5.0), center + Vec2::new(3.0, 5.0)],
                stroke,
            );
            painter.line_segment(
                [center + Vec2::new(-1.0, 0.0), center + Vec2::new(-1.0, 3.0)],
                stroke,
            );
            painter.line_segment(
                [center + Vec2::new(1.0, 0.0), center + Vec2::new(1.0, 3.0)],
                stroke,
            );
        }
        TunnelAction::Files => {
            painter.line_segment(
                [
                    center + Vec2::new(-6.0, -3.0),
                    center + Vec2::new(-2.0, -3.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + Vec2::new(-2.0, -3.0),
                    center + Vec2::new(0.0, -1.0),
                ],
                stroke,
            );
            painter.line_segment(
                [center + Vec2::new(0.0, -1.0), center + Vec2::new(6.0, -1.0)],
                stroke,
            );
            painter.line_segment(
                [
                    center + Vec2::new(-6.0, -3.0),
                    center + Vec2::new(-6.0, 5.0),
                ],
                stroke,
            );
            painter.line_segment(
                [center + Vec2::new(-6.0, 5.0), center + Vec2::new(5.0, 5.0)],
                stroke,
            );
            painter.line_segment(
                [center + Vec2::new(5.0, 5.0), center + Vec2::new(6.0, -1.0)],
                stroke,
            );
            painter.line_segment(
                [
                    center + Vec2::new(-6.0, -1.0),
                    center + Vec2::new(6.0, -1.0),
                ],
                stroke,
            );
        }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn connected(s: &ConnectionSnapshot) -> bool {
    matches!(&s.status, ConnectionStatus::Connected)
}
fn format_transfer_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}
fn uptime_label(connected_at: Option<&str>) -> Option<String> {
    let started = chrono::DateTime::parse_from_rfc3339(connected_at?)
        .ok()?
        .with_timezone(&chrono::Utc);
    let secs = (chrono::Utc::now() - started).num_seconds().max(0);
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    let seconds = secs % 60;
    Some(if hours > 0 {
        format!("{hours}h {minutes:02}m")
    } else if minutes > 0 {
        format!("{minutes}m {seconds:02}s")
    } else {
        format!("{seconds}s")
    })
}
fn mask_ip_text(value: &str, reveal: bool) -> String {
    if reveal {
        return value.to_owned();
    }
    static IPV4: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    IPV4.get_or_init(|| {
        regex::Regex::new(r"\b(?:\d{1,3}\.){3}\d{1,3}\b").expect("valid IPv4 pattern")
    })
    .replace_all(value, |captures: &regex::Captures<'_>| {
        format!("{}.x.x.x", captures[0].split('.').next().unwrap_or("x"))
    })
    .into_owned()
}
fn page_title(p: Page) -> &'static str {
    match p {
        Page::Home => "Home",
        Page::Servers => "SSH Tunnels",
        Page::Connection => "Connection",
        Page::Explorer => "File Explorer",
        Page::Settings => "Settings",
    }
}
fn page_description(p: Page) -> &'static str {
    match p {
        Page::Home => "",
        Page::Servers => "Manage secure tunnel connections across your infrastructure.",
        Page::Connection => "",
        Page::Explorer => "Browse and transfer files between this computer and the SSH server.",
        Page::Settings => "Manage connections, routing, tools, and logs.",
    }
}

fn location_label(location: &IpLocation) -> String {
    if location.country.trim().is_empty() {
        "Unknown location".to_owned()
    } else {
        location.country.clone()
    }
}

async fn lookup_ip_location(ip: &str) -> Option<IpLocation> {
    let parsed = ip.parse::<std::net::IpAddr>().ok()?;
    if parsed.is_loopback() || parsed.is_private_or_local() {
        return None;
    }
    let response = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .ok()?
        .get(format!("https://ipapi.co/{parsed}/json/"))
        .header(reqwest::header::ACCEPT, "application/json")
        .header(reqwest::header::USER_AGENT, "SSHPilot/0.1")
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let value = response.json::<serde_json::Value>().await.ok()?;
    if value
        .get("error")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
    {
        return None;
    }
    let country = value
        .get("country_name")
        .or_else(|| value.get("country"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned();
    let latitude = json_number(value.get("latitude"))?;
    let longitude = json_number(value.get("longitude"))?;
    if !(-90.0..=90.0).contains(&latitude)
        || !(-180.0..=180.0).contains(&longitude)
        || country.is_empty()
    {
        return None;
    }
    Some(IpLocation {
        country,
        latitude: latitude as f32,
        longitude: longitude as f32,
    })
}

fn json_number(value: Option<&serde_json::Value>) -> Option<f64> {
    value
        .and_then(serde_json::Value::as_f64)
        .or_else(|| value.and_then(serde_json::Value::as_str)?.parse().ok())
        .filter(|number| number.is_finite())
}

trait IpAddrLocalExt {
    fn is_private_or_local(self) -> bool;
}

impl IpAddrLocalExt for std::net::IpAddr {
    fn is_private_or_local(self) -> bool {
        match self {
            std::net::IpAddr::V4(ip) => {
                ip.is_private() || ip.is_link_local() || ip.is_broadcast() || ip.is_unspecified()
            }
            std::net::IpAddr::V6(ip) => {
                ip.is_unique_local() || ip.is_unicast_link_local() || ip.is_unspecified()
            }
        }
    }
}

struct MapRouteContext<'a> {
    home: Option<&'a IpLocation>,
    server: Option<&'a IpLocation>,
    loading: bool,
    connected: bool,
    download_bytes: u64,
    upload_bytes: u64,
}

impl NativeApp {
    fn paint_proxy_map(&mut self, ui: &mut egui::Ui, size: Vec2, ctx: MapRouteContext<'_>) {
        let MapRouteContext {
            home,
            server,
            loading,
            connected,
            download_bytes,
            upload_bytes,
        } = ctx;
        const TILE_SIZE: f32 = 256.0;
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let map = rect.shrink2(Vec2::new(8.0, 8.0));
        let (zoom, center_x, center_y) = osm_map_view(map.size(), home, server);
        let world_tiles = 1_i64 << zoom;
        let world_left = center_x - map.width() * 0.5;
        let world_top = center_y - map.height() * 0.5;
        let first_x = (world_left / TILE_SIZE).floor() as i64;
        let last_x = ((world_left + map.width()) / TILE_SIZE).floor() as i64;
        let first_y = (world_top / TILE_SIZE).floor().max(0.0) as i64;
        let last_y = ((world_top + map.height()) / TILE_SIZE)
            .floor()
            .min(world_tiles as f32 - 1.0) as i64;
        let mut visible = Vec::new();
        for tile_x in first_x..=last_x {
            for tile_y in first_y..=last_y {
                if !(0..world_tiles).contains(&tile_y) {
                    continue;
                }
                let wrapped_x = tile_x.rem_euclid(world_tiles) as u32;
                let tile_y = tile_y as u32;
                let key = (zoom, wrapped_x, tile_y);
                let position = egui::pos2(
                    map.left() + tile_x as f32 * TILE_SIZE - world_left,
                    map.top() + tile_y as f32 * TILE_SIZE - world_top,
                );
                visible.push((
                    key,
                    egui::Rect::from_min_size(position, Vec2::splat(TILE_SIZE)),
                ));
            }
        }
        self.request_osm_tiles(visible.iter().map(|(key, _)| *key));

        // Rounded backdrop + border drawn UNCLIPPED so the corners actually
        // show; the square map tiles are clipped to the inset `map` rect below,
        // so they never overpaint the rounded corners.
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(12), app_color(20, 25, 31));
        ui.painter().rect_stroke(
            rect,
            egui::CornerRadius::same(12),
            Stroke::new(1.0_f32, app_color(38, 38, 38)),
            egui::StrokeKind::Inside,
        );
        // Map tiles and route markers clip to the inset rect.
        let painter = ui.painter().with_clip_rect(map);
        for (key, tile_rect) in &visible {
            if let Some(texture) = self.osm_tiles.get(key) {
                painter.image(
                    texture.id(),
                    *tile_rect,
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            } else {
                painter.rect_filled(*tile_rect, egui::CornerRadius::ZERO, app_color(31, 38, 45));
            }
        }
        let home_point =
            home.map(|location| osm_screen_point(location, zoom, center_x, center_y, map));
        let server_point =
            server.map(|location| osm_screen_point(location, zoom, center_x, center_y, map));
        if connected {
            if let (Some(start), Some(end)) = (home_point, server_point) {
                painter.line_segment(
                    [start, end],
                    Stroke::new(2.0_f32, Color32::from_rgba_unmultiplied(91, 225, 194, 190)),
                );
            }
        }
        for (point, color, location) in [
            (home_point, Color32::from_rgb(81, 224, 195), home),
            (server_point, Color32::from_rgb(235, 248, 247), server),
        ] {
            if let Some(point) = point {
                painter.circle_filled(
                    point,
                    22.0,
                    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 54),
                );
                let pin = vec![
                    point + Vec2::new(0.0, -12.0),
                    point + Vec2::new(8.0, -5.0),
                    point + Vec2::new(8.0, 1.0),
                    point + Vec2::new(5.0, 6.0),
                    point + Vec2::new(0.0, 13.0),
                    point + Vec2::new(-5.0, 6.0),
                    point + Vec2::new(-8.0, 1.0),
                    point + Vec2::new(-8.0, -5.0),
                ];
                painter.add(egui::Shape::convex_polygon(
                    pin,
                    color,
                    Stroke::new(1.0_f32, Color32::from_rgb(28, 34, 37)),
                ));
                painter.circle_filled(point + Vec2::new(0.0, -3.0), 2.5, app_color(28, 34, 37));
                if let Some(location) = location {
                    let label = location_label(location);
                    painter.text(
                        point + Vec2::new(13.0, -14.0),
                        egui::Align2::LEFT_CENTER,
                        &label,
                        egui::FontId::proportional(11.0),
                        Color32::from_rgb(238, 243, 243),
                    );
                }
            }
        }
        let card_gap = 12.0;
        let card_width = (map.width() - card_gap * 3.0) * 0.5;
        let card_height = 96.0;
        let card_fill = app_color(10, 10, 10);
        let card_border = app_color(44, 44, 44);
        for (index, (title, arrow, accent, value, note)) in [
            (
                "DOWNLOAD",
                "↓",
                app_color(78, 222, 163),
                if connected || download_bytes > 0 {
                    format_transfer_bytes(download_bytes)
                } else {
                    "—".into()
                },
                "downloaded this session",
            ),
            (
                "UPLOAD",
                "↑",
                app_color(245, 177, 92),
                if connected || upload_bytes > 0 {
                    format_transfer_bytes(upload_bytes)
                } else {
                    "—".into()
                },
                "uploaded this session",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let card = egui::Rect::from_min_size(
                egui::pos2(
                    map.left() + card_gap + index as f32 * (card_width + card_gap),
                    map.bottom() - card_height - card_gap,
                ),
                Vec2::new(card_width, card_height),
            );
            painter.rect_filled(
                card,
                egui::CornerRadius::same(10),
                Color32::from_rgba_unmultiplied(card_fill.r(), card_fill.g(), card_fill.b(), 235),
            );
            painter.rect_stroke(
                card,
                egui::CornerRadius::same(10),
                Stroke::new(1.0_f32, card_border),
                egui::StrokeKind::Inside,
            );
            painter.text(
                card.left_top() + Vec2::new(14.0, 12.0),
                egui::Align2::LEFT_TOP,
                arrow,
                egui::FontId::monospace(14.0),
                accent,
            );
            painter.text(
                card.left_top() + Vec2::new(32.0, 13.0),
                egui::Align2::LEFT_TOP,
                title,
                egui::FontId::monospace(10.0),
                app_color(140, 140, 140),
            );
            painter.text(
                card.left_top() + Vec2::new(14.0, 36.0),
                egui::Align2::LEFT_TOP,
                value,
                egui::FontId::monospace(20.0),
                app_color(237, 237, 237),
            );
            painter.text(
                card.left_bottom() + Vec2::new(14.0, -12.0),
                egui::Align2::LEFT_BOTTOM,
                note,
                egui::FontId::monospace(9.0),
                app_color(120, 120, 120),
            );
        }
        let any_tiles = visible
            .iter()
            .any(|(key, _)| self.osm_tiles.contains_key(key));
        if !any_tiles {
            let text = if !self.pending_osm_tiles.is_empty() {
                "Loading OpenStreetMap…"
            } else if loading {
                "Finding approximate IP locations…"
            } else if connected {
                "Map tiles or location data are unavailable"
            } else {
                "Connect to map your SSH proxy route"
            };
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(12.0),
                app_color(158, 171, 181),
            );
        } else if home_point.is_none() && server_point.is_none() {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                if loading {
                    "Finding approximate IP locations…"
                } else {
                    "IP location data is unavailable"
                },
                egui::FontId::proportional(12.0),
                app_color(55, 64, 72),
            );
        }
        if self.osm_tiles.len() > 64 {
            let visible_keys = visible
                .iter()
                .map(|(key, _)| *key)
                .collect::<std::collections::BTreeSet<_>>();
            let evict = self
                .osm_tiles
                .keys()
                .find(|key| !visible_keys.contains(key))
                .copied();
            if let Some(key) = evict {
                self.osm_tiles.remove(&key);
            }
        }
    }

    fn request_osm_tiles(&mut self, keys: impl IntoIterator<Item = OsmTileKey>) {
        for key in keys {
            if self.osm_tiles.contains_key(&key) || self.pending_osm_tiles.contains(&key) {
                continue;
            }
            if self
                .failed_osm_tiles
                .get(&key)
                .is_some_and(|failed| failed.elapsed() < std::time::Duration::from_secs(60))
            {
                continue;
            }
            if self.pending_osm_tiles.len() >= 12 {
                break;
            }
            self.failed_osm_tiles.remove(&key);
            self.pending_osm_tiles.insert(key);
            let client = self.osm_http_client.clone();
            let sender = self.osm_tile_sender.clone();
            let slots = self.osm_tile_slots.clone();
            let cache_path = app_data_dir()
                .join("osm-tiles")
                .join(key.0.to_string())
                .join(key.1.to_string())
                .join(format!("{}.png", key.2));
            self.runtime.spawn(async move {
                let image = match slots.acquire_owned().await {
                    Ok(_permit) => load_osm_tile(client, cache_path, key).await,
                    Err(_) => None,
                };
                let _ = sender.send(OsmTileEvent { key, image });
            });
        }
    }
}

fn osm_map_view(
    size: Vec2,
    home: Option<&IpLocation>,
    server: Option<&IpLocation>,
) -> (u8, f32, f32) {
    let mut zoom = if home.is_some() || server.is_some() {
        4
    } else {
        1
    };
    if let (Some(home), Some(server)) = (home, server) {
        zoom = 1;
        for candidate in 1..=10 {
            let (home_x, home_y) = osm_world_xy(home.longitude, home.latitude, candidate);
            let (mut server_x, server_y) =
                osm_world_xy(server.longitude, server.latitude, candidate);
            let world_size = 256.0 * (1_u32 << candidate) as f32;
            if (home_x - server_x).abs() > world_size * 0.5 {
                if server_x < home_x {
                    server_x += world_size;
                } else {
                    server_x -= world_size;
                }
            }
            let span_x = (home_x - server_x).abs();
            let span_y = (home_y - server_y).abs();
            if span_x <= size.x * 0.55 && span_y <= size.y * 0.55 {
                zoom = candidate;
            } else {
                break;
            }
        }
    }
    let world_size = 256.0 * (1_u32 << zoom) as f32;
    let (mut center_x, center_y) = match (home, server) {
        (Some(home), Some(server)) => {
            let (home_x, home_y) = osm_world_xy(home.longitude, home.latitude, zoom);
            let (mut server_x, server_y) = osm_world_xy(server.longitude, server.latitude, zoom);
            if (home_x - server_x).abs() > world_size * 0.5 {
                if server_x < home_x {
                    server_x += world_size;
                } else {
                    server_x -= world_size;
                }
            }
            ((home_x + server_x) * 0.5, (home_y + server_y) * 0.5)
        }
        (Some(location), None) | (None, Some(location)) => {
            osm_world_xy(location.longitude, location.latitude, zoom)
        }
        (None, None) => (world_size * 0.5, world_size * 0.46),
    };
    center_x = center_x.rem_euclid(world_size);
    let center_y = center_y.clamp(size.y * 0.5, world_size - size.y * 0.5);
    (zoom, center_x, center_y)
}

fn osm_world_xy(longitude: f32, latitude: f32, zoom: u8) -> (f32, f32) {
    let world_size = 256.0 * (1_u32 << zoom) as f32;
    let x = ((longitude + 180.0) / 360.0) * world_size;
    let latitude = latitude.clamp(-85.0511, 85.0511).to_radians();
    let y = (1.0 - (latitude.tan().asinh() / std::f32::consts::PI)) * 0.5 * world_size;
    (x, y)
}

fn osm_screen_point(
    location: &IpLocation,
    zoom: u8,
    center_x: f32,
    center_y: f32,
    map: egui::Rect,
) -> egui::Pos2 {
    let (mut x, y) = osm_world_xy(location.longitude, location.latitude, zoom);
    let world_size = 256.0 * (1_u32 << zoom) as f32;
    if x - center_x > world_size * 0.5 {
        x -= world_size;
    } else if center_x - x > world_size * 0.5 {
        x += world_size;
    }
    egui::pos2(map.center().x + x - center_x, map.center().y + y - center_y)
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct OsmTileCacheMeta {
    expires_at: u64,
    etag: Option<String>,
    last_modified: Option<String>,
}

struct CachedOsmTile {
    bytes: Vec<u8>,
    meta: OsmTileCacheMeta,
}

async fn load_osm_tile(
    client: reqwest::Client,
    cache_path: PathBuf,
    key: OsmTileKey,
) -> Option<egui::ColorImage> {
    let read_path = cache_path.clone();
    let cached = tokio::task::spawn_blocking(move || read_osm_tile_cache(&read_path))
        .await
        .ok()
        .flatten();
    let now = chrono::Utc::now().timestamp().max(0) as u64;
    if let Some(cache) = cached.as_ref().filter(|cache| cache.meta.expires_at > now) {
        return decode_osm_tile(cache.bytes.clone()).await;
    }

    let mut request = client.get(format!(
        "https://tile.openstreetmap.org/{}/{}/{}.png",
        key.0, key.1, key.2
    ));
    if let Some(cache) = &cached {
        if let Some(etag) = &cache.meta.etag {
            request = request.header(reqwest::header::IF_NONE_MATCH, etag);
        }
        if let Some(last_modified) = &cache.meta.last_modified {
            request = request.header(reqwest::header::IF_MODIFIED_SINCE, last_modified);
        }
    }
    let response = request.send().await.ok()?;
    let expires_at = osm_response_expiry(response.headers(), now);
    if response.status() == reqwest::StatusCode::NOT_MODIFIED {
        let mut cache = cached?;
        cache.meta.expires_at = expires_at.unwrap_or(now + 7 * 24 * 60 * 60);
        let write_path = cache_path.clone();
        let meta = cache.meta;
        let _ = tokio::task::spawn_blocking(move || write_osm_tile_meta(&write_path, &meta)).await;
        return decode_osm_tile(cache.bytes).await;
    }
    let response = response.error_for_status().ok()?;
    if response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| !value.starts_with("image/"))
    {
        return None;
    }
    let headers = response.headers().clone();
    let bytes = response.bytes().await.ok()?.to_vec();
    let meta = OsmTileCacheMeta {
        expires_at: expires_at.unwrap_or(now + 7 * 24 * 60 * 60),
        etag: headers
            .get(reqwest::header::ETAG)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned),
        last_modified: headers
            .get(reqwest::header::LAST_MODIFIED)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned),
    };
    if !osm_response_no_store(&headers) {
        let write_path = cache_path.clone();
        let write_bytes = bytes.clone();
        let write_meta = serde_json::to_vec(&meta).ok()?;
        let _ = tokio::task::spawn_blocking(move || {
            write_osm_tile_cache(&write_path, &write_bytes, &write_meta)
        })
        .await;
    }
    decode_osm_tile(bytes).await
}

fn osm_response_no_store(headers: &reqwest::header::HeaderMap) -> bool {
    headers
        .get(reqwest::header::CACHE_CONTROL)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .split(',')
        .any(|directive| directive.trim().eq_ignore_ascii_case("no-store"))
}

fn osm_response_expiry(headers: &reqwest::header::HeaderMap, now: u64) -> Option<u64> {
    let cache_control = headers
        .get(reqwest::header::CACHE_CONTROL)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if cache_control.split(',').any(|directive| {
        directive.trim().eq_ignore_ascii_case("no-store")
            || directive.trim().eq_ignore_ascii_case("no-cache")
    }) {
        return Some(now);
    }
    if let Some(max_age) = cache_control.split(',').find_map(|directive| {
        let (name, value) = directive.trim().split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case("max-age")
            .then(|| value.trim_matches('"').parse::<u64>().ok())
            .flatten()
    }) {
        return Some(now.saturating_add(max_age));
    }
    headers
        .get(reqwest::header::EXPIRES)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| chrono::DateTime::parse_from_rfc2822(value).ok())
        .map(|expiry| expiry.timestamp().max(0) as u64)
}

fn read_osm_tile_cache(path: &Path) -> Option<CachedOsmTile> {
    let bytes = std::fs::read(path).ok()?;
    let meta_path = path.with_extension("json");
    let meta = std::fs::read(meta_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<OsmTileCacheMeta>(&bytes).ok())
        .unwrap_or_else(|| {
            let modified = std::fs::metadata(path)
                .ok()
                .and_then(|metadata| metadata.modified().ok());
            let expires_at = modified
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|time| time.as_secs().saturating_add(7 * 24 * 60 * 60))
                .unwrap_or_default();
            OsmTileCacheMeta {
                expires_at,
                etag: None,
                last_modified: None,
            }
        });
    Some(CachedOsmTile { bytes, meta })
}

fn write_osm_tile_cache(path: &Path, bytes: &[u8], meta: &[u8]) {
    if let Some(parent) = path.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    if std::fs::write(path, bytes).is_ok() {
        let _ = std::fs::write(path.with_extension("json"), meta);
    }
}

fn write_osm_tile_meta(path: &Path, meta: &OsmTileCacheMeta) {
    if let Ok(bytes) = serde_json::to_vec(meta) {
        let _ = std::fs::write(path.with_extension("json"), bytes);
    }
}

async fn decode_osm_tile(bytes: Vec<u8>) -> Option<egui::ColorImage> {
    tokio::task::spawn_blocking(move || {
        let mut image = image::load_from_memory(&bytes).ok()?.to_rgba8();
        for pixel in image.pixels_mut() {
            let [red, green, blue, alpha] = pixel.0;
            let water = blue as i16 > red as i16 + 12 && blue as i16 > green as i16 + 4;
            let luminance = (red as u16 * 30 + green as u16 * 59 + blue as u16 * 11) / 100;
            let shade = if water {
                29 + (luminance as u8 / 24).min(8)
            } else {
                31 + ((luminance as u32 * 18) / 100) as u8
            };
            *pixel = image::Rgba([shade, shade, shade, alpha]);
        }
        let size = [image.width() as usize, image.height() as usize];
        Some(egui::ColorImage::from_rgba_unmultiplied(
            size,
            image.as_raw(),
        ))
    })
    .await
    .ok()
    .flatten()
}

fn validate_routing_profile(profile: &RoutingProfile) -> Result<(), String> {
    for (label, values) in [
        ("IP address", &profile.ips),
        ("subnet", &profile.subnets),
        ("exclusion", &profile.exclusions),
    ] {
        for value in values {
            let (address, prefix) = value.trim().split_once('/').unwrap_or((value.trim(), ""));
            let address = address
                .parse::<std::net::IpAddr>()
                .map_err(|_| format!("Invalid {label}: {value}"))?;
            if !prefix.is_empty() {
                let max = if address.is_ipv4() { 32 } else { 128 };
                if prefix.parse::<u8>().map_or(true, |prefix| prefix > max) {
                    return Err(format!("Invalid {label}: {value}"));
                }
            }
        }
    }
    for value in &profile.domains {
        let domain = value.trim().trim_end_matches('.');
        if domain.is_empty()
            || domain.len() > 253
            || !domain.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            })
        {
            return Err(format!("Invalid domain: {domain}"));
        }
    }
    let has_targets = match profile.mode {
        RoutingMode::All => true,
        RoutingMode::SelectedIps => !profile.ips.is_empty(),
        RoutingMode::SelectedSubnets => !profile.subnets.is_empty(),
        RoutingMode::SelectedDomains => !profile.domains.is_empty(),
        RoutingMode::Hybrid => {
            !profile.ips.is_empty() || !profile.subnets.is_empty() || !profile.domains.is_empty()
        }
    };
    if has_targets {
        Ok(())
    } else {
        Err("Add at least one target for the selected routing mode.".into())
    }
}
fn field(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.vertical(|ui| {
        ui.label(label);
        ui.add(egui::TextEdit::singleline(value).desired_width(180.0));
    });
}

fn form_text_field(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut String,
    width: f32,
    hint: &str,
    masked: bool,
) {
    let width = width.max(84.0);
    ui.allocate_ui_with_layout(
        Vec2::new(width, 68.0),
        egui::Layout::top_down(egui::Align::Min),
        |field| {
            field.label(
                RichText::new(label)
                    .size(12.0)
                    .strong()
                    .color(app_color(205, 205, 205)),
            );
            field.add_space(5.0);
            let edit = egui::TextEdit::singleline(value)
                .password(masked)
                .margin(Vec2::new(11.0, 7.0))
                .desired_width((width - 22.0).max(62.0))
                .background_color(app_color(27, 27, 27))
                .hint_text(RichText::new(hint).color(placeholder_color()));
            field.add_sized(Vec2::new(width, 40.0), edit);
        },
    );
}

fn form_choice_card<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    selected: &mut T,
    value: T,
    title: &str,
    description: &str,
) {
    let active = *selected == value;
    egui::Frame::new()
        .fill(if active {
            app_color(30, 30, 30)
        } else {
            app_color(21, 21, 21)
        })
        .stroke(Stroke::new(
            1.0_f32,
            if active {
                app_color(175, 175, 175)
            } else {
                app_color(82, 82, 82)
            },
        ))
        .corner_radius(10)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |card| {
            card.radio_value(selected, value, title)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            card.label(
                RichText::new(description)
                    .size(12.0)
                    .color(app_color(160, 160, 160)),
            );
        });
    ui.add_space(6.0);
}

fn routing_list_field(
    ui: &mut egui::Ui,
    title: &str,
    description: &str,
    placeholder: &str,
    values: &mut Vec<String>,
) {
    let mut text = values.join("\n");
    egui::Frame::new()
        .fill(app_color(21, 21, 21))
        .stroke(Stroke::new(1.0_f32, app_color(38, 38, 38)))
        .corner_radius(12)
        .inner_margin(egui::Margin::same(14))
        .show(ui, |field| {
            field.horizontal(|field| {
                field.label(
                    RichText::new(title)
                        .size(13.0)
                        .strong()
                        .color(app_color(220, 220, 220)),
                );
                field.with_layout(egui::Layout::right_to_left(egui::Align::Center), |field| {
                    let count = values.len();
                    field.label(
                        RichText::new(format!(
                            "{count} {}",
                            if count == 1 { "entry" } else { "entries" }
                        ))
                        .size(10.0)
                        .color(app_color(150, 150, 150)),
                    );
                });
            });
            field.label(
                RichText::new(description)
                    .size(11.0)
                    .color(app_color(160, 160, 160)),
            );
            field.add_space(10.0);
            let width = field.available_width();
            let input_size = Vec2::new(width, 124.0);
            let (input_rect, _) = field.allocate_exact_size(input_size, egui::Sense::hover());
            field.painter().rect_filled(
                input_rect,
                egui::CornerRadius::same(8),
                app_color(27, 27, 27),
            );
            let response = field.put(
                input_rect,
                egui::TextEdit::multiline(&mut text)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(width)
                    .desired_rows(4)
                    .margin(Vec2::new(10.0, 8.0))
                    .frame(false)
                    .hint_text(RichText::new(placeholder).color(placeholder_color())),
            );
            let input_stroke = if response.has_focus() {
                Stroke::new(1.5_f32, app_color(190, 190, 190))
            } else if response.hovered() {
                Stroke::new(1.0_f32, app_color(105, 105, 105))
            } else {
                Stroke::new(1.0_f32, app_color(65, 65, 65))
            };
            field.painter().rect_stroke(
                input_rect,
                egui::CornerRadius::same(8),
                input_stroke,
                egui::StrokeKind::Inside,
            );
            if response.changed() {
                *values = text
                    .lines()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned)
                    .collect();
            }
        });
    ui.add_space(8.0);
}
fn empty_profile() -> ServerProfile {
    ServerProfile {
        id: uuid::Uuid::new_v4().to_string(),
        name: String::new(),
        hostname: String::new(),
        port: 22,
        username: "root".into(),
        auth_method: AuthMethod::SshAgent,
        private_key_path: None,
        routing_mode: RoutingMode::All,
        dns_enabled: true,
        auto_reconnect: true,
        tags: Vec::new(),
        last_connected_at: None,
        status: ServerProfileStatus::Available,
    }
}

async fn fetch_public_ip(services: &[String]) -> Result<String, errors::Error> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .map_err(|e| errors::Error::Diagnostic(e.to_string()))?;
    for service in services {
        if let Ok(response) = client.get(service).send().await {
            if response.status().is_success() {
                let body = response
                    .text()
                    .await
                    .map_err(|e| errors::Error::Diagnostic(e.to_string()))?;
                let ip = body.trim();
                if ip.parse::<std::net::IpAddr>().is_ok() {
                    return Ok(ip.into());
                }
            }
        }
    }
    Err(errors::Error::Diagnostic(
        "All public IP services failed.".into(),
    ))
}

fn configured_ip_services(settings: &std::collections::HashMap<String, String>) -> Vec<String> {
    let services = settings
        .get("ipCheckServices")
        .and_then(|value| serde_json::from_str::<Vec<String>>(value).ok())
        .unwrap_or_else(|| {
            vec![
                "https://api.ipify.org".into(),
                "https://ifconfig.me/ip".into(),
            ]
        })
        .into_iter()
        .map(|service| service.trim().to_owned())
        .filter(|service| !service.is_empty())
        .collect::<Vec<_>>();
    if services.is_empty() {
        vec![
            "https://api.ipify.org".into(),
            "https://ifconfig.me/ip".into(),
        ]
    } else {
        services
    }
}

pub fn run_askpass_if_requested() -> bool {
    if std::env::var("SSHPILOT_ASKPASS_KIND").ok().as_deref() != Some("sudo") {
        return false;
    }
    let prompt = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "[local sudo] Password: ".into());
    let script = format!(
        "try\nset response to text returned of (display dialog \"{}\" default answer \"\" with hidden answer buttons {{\"OK\", \"Cancel\"}} default button \"OK\" with title \"SSHPilot\")\nreturn response\non error number -128\nerror number -128\nend try",
        prompt.replace('\\', "\\\\").replace('"', "\\\"")
    );
    let output = std::process::Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .output();
    match output {
        Ok(output) if output.status.success() => {
            println!("{}", String::from_utf8_lossy(&output.stdout).trim())
        }
        _ => std::process::exit(1),
    }
    true
}

fn reveal_in_file_manager(path: &Path) {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open")
            .arg("-R")
            .arg(path)
            .spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(parent) = path.parent() {
            let _ = std::process::Command::new("xdg-open").arg(parent).spawn();
        }
    }
}

fn default_download_dir() -> String {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from));
    if let Some(home) = home {
        let downloads = home.join("Downloads");
        if downloads.is_dir() {
            return downloads.to_string_lossy().into_owned();
        }
        return home.to_string_lossy().into_owned();
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .to_string_lossy()
        .into_owned()
}

fn app_data_dir() -> PathBuf {
    if cfg!(target_os = "macos") {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
            .join("Library/Application Support/com.sshpilot.app")
    } else if cfg!(target_os = "windows") {
        PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("com.sshpilot.app")
    } else {
        PathBuf::from(std::env::var_os("XDG_DATA_HOME").unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join(".local/share")
                .into()
        }))
        .join("com.sshpilot.app")
    }
}

fn app_style(theme: ThemeMode) -> egui::Style {
    LIGHT_THEME.store(theme.is_light(), Ordering::Relaxed);
    DARK_VARIANT.store(theme.dark_variant().as_u8(), Ordering::Relaxed);
    let mut style = egui::Style::default();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(7.0, 4.0);
    style.spacing.interact_size = Vec2::new(34.0, 26.0);
    style.spacing.window_margin = egui::Margin::same(12);
    style.spacing.icon_spacing = 6.0;
    style.visuals = if theme.is_light() {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    style.spacing.combo_height = 28.0;
    let mono = |size: f32| egui::FontId::new(size, egui::FontFamily::Monospace);
    style.text_styles.insert(egui::TextStyle::Body, mono(13.0));
    style
        .text_styles
        .insert(egui::TextStyle::Button, mono(13.0));
    style
        .text_styles
        .insert(egui::TextStyle::Heading, mono(22.0));
    style.text_styles.insert(egui::TextStyle::Small, mono(11.0));
    style
        .text_styles
        .insert(egui::TextStyle::Monospace, mono(12.0));
    style.visuals.panel_fill = app_color(21, 21, 21);
    style.visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
    style.visuals.window_fill = app_color(8, 8, 8);
    style.visuals.extreme_bg_color = app_color(8, 8, 8);
    style.visuals.faint_bg_color = app_color(26, 26, 26);
    style.visuals.code_bg_color = app_color(21, 21, 21);
    style.visuals.override_text_color = Some(app_color(237, 237, 237));
    style.visuals.hyperlink_color = app_color(237, 237, 237);
    style.visuals.selection.bg_fill = app_color(60, 60, 60);
    style.visuals.selection.stroke = Stroke::new(1.0_f32, app_color(237, 237, 237));
    style.visuals.widgets.noninteractive.bg_fill = app_color(26, 26, 26);
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, app_color(160, 160, 160));
    style.visuals.widgets.inactive.bg_fill = app_color(26, 26, 26);
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, app_color(38, 38, 38));
    style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, app_color(237, 237, 237));
    style.visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(6);
    style.visuals.widgets.hovered.bg_fill = app_color(38, 38, 38);
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, app_color(90, 90, 90));
    style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, app_color(250, 250, 250));
    style.visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(6);
    style.visuals.widgets.active.bg_fill = app_color(52, 52, 52);
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, app_color(140, 140, 140));
    style.visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, app_color(250, 250, 250));
    style.visuals.widgets.active.corner_radius = egui::CornerRadius::same(6);
    style.visuals.widgets.open.bg_fill = app_color(26, 26, 26);
    style.visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, app_color(38, 38, 38));
    style.visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, app_color(237, 237, 237));
    style.visuals.widgets.open.corner_radius = egui::CornerRadius::same(6);
    style
}

pub fn run() {
    let data_dir = app_data_dir();
    std::fs::create_dir_all(&data_dir).expect("create application data directory");
    #[cfg(unix)]
    install_shutdown_signal_handlers();
    let runtime = Runtime::new().expect("create async runtime");
    let database = runtime
        .block_on(Database::open(&data_dir))
        .expect("open SSHPilot database");
    let logs = LogBuffer::seed();
    let stale_processes = runtime.block_on(tunnel::sshuttle::cleanup_orphaned_sshuttle_processes());
    if stale_processes > 0 {
        logs.push(
            models::logs::LogLevel::Info,
            "tunnel",
            format!(
                "Disconnected {stale_processes} leftover sshuttle process(es) from a previous session"
            ),
        );
    }
    let settings_map = runtime
        .block_on(settings::list_settings(&database))
        .unwrap_or_default();
    let theme = ThemeMode::from_setting(
        settings_map
            .get("theme")
            .map(|value| value.as_str())
            .unwrap_or("dark"),
    );
    let state = AppState {
        database,
        tunnel_manager: Arc::new(Mutex::new(TunnelManager::new(logs.clone()))),
        routing_manager: Arc::new(Mutex::new(RoutingManager::new(logs.clone()))),
        logs,
        minimize_to_tray: Arc::new(AtomicBool::new(
            settings_map
                .get("minimizeToTray")
                .is_some_and(|v| v == "true"),
        )),
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("SSHPilot")
        .with_inner_size(Vec2::new(1440.0, 900.0))
        .with_min_inner_size(Vec2::new(1000.0, 680.0));
    #[cfg(target_os = "macos")]
    {
        viewport = viewport
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false)
            .with_titlebar_buttons_shown(false);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let _ = eframe::run_native(
        "SSHPilot",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_style(app_style(theme));
            #[cfg(target_os = "macos")]
            macos_menu::install(theme);
            let logo = image::load_from_memory(include_bytes!("../app-icon.png"))
                .expect("decode app icon")
                .to_rgba8();
            let size = [logo.width() as usize, logo.height() as usize];
            let logo = cc.egui_ctx.load_texture(
                "sshpilot-logo",
                egui::ColorImage::from_rgba_unmultiplied(size, logo.as_raw()),
                egui::TextureOptions::LINEAR,
            );
            Ok(Box::new(NativeApp::new(runtime, state, logo)))
        }),
    );
}

#[cfg(test)]
mod explorer_tests {
    use super::*;

    #[test]
    fn natural_sort_orders_numbers_numerically() {
        let mut names = vec!["file10", "file2", "file1", "File20", "file1a", "file1b"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            vec!["file1", "file1a", "file1b", "file2", "file10", "File20"]
        );
    }

    #[test]
    fn natural_sort_is_case_insensitive() {
        let mut names = vec!["banana", "Apple", "cherry"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(names, vec!["Apple", "banana", "cherry"]);
    }

    #[test]
    fn glyph_kinds_map_extensions() {
        assert_eq!(file_glyph_kind("photo.png", "png"), FileGlyphKind::Image);
        assert_eq!(file_glyph_kind("bundle.zip", "zip"), FileGlyphKind::Archive);
        assert_eq!(file_glyph_kind("main.rs", "rs"), FileGlyphKind::Code);
        assert_eq!(
            file_glyph_kind("package.json", "json"),
            FileGlyphKind::Config
        );
        assert_eq!(
            file_glyph_kind(".env.local", "local"),
            FileGlyphKind::Config
        );
        assert_eq!(file_glyph_kind("doc.pdf", "pdf"), FileGlyphKind::Pdf);
        assert_eq!(file_glyph_kind("notes.md", "md"), FileGlyphKind::Doc);
        assert_eq!(file_glyph_kind("mystery", ""), FileGlyphKind::Plain);
    }

    #[test]
    fn modified_dates_render_fully() {
        assert_eq!(format_file_modified(None), "—");
        let formatted = format_file_modified(Some(1_700_000_000));
        assert_ne!(formatted, "—");
        assert_eq!(formatted.len(), 16);
    }

    #[test]
    fn eta_formats_minutes_and_seconds() {
        assert_eq!(format_transfer_eta(f64::INFINITY), "—");
        assert_eq!(format_transfer_eta(0.0), "—");
        assert_eq!(format_transfer_eta(45.0), "45s");
        assert_eq!(format_transfer_eta(125.0), "2m 05s");
    }

    #[test]
    fn transfer_bytes_format() {
        assert_eq!(format_transfer_bytes(0), "0 B");
        assert_eq!(format_transfer_bytes(2048), "2.0 KB");
        assert_eq!(format_transfer_bytes(5 * 1024 * 1024), "5.0 MB");
    }

    #[test]
    fn path_history_truncates_forward_branches() {
        let mut history = Vec::new();
        let mut pos = 0;
        push_path_history(&mut history, &mut pos, PathBuf::from("/a"));
        push_path_history(&mut history, &mut pos, PathBuf::from("/b"));
        push_path_history(&mut history, &mut pos, PathBuf::from("/c"));
        assert_eq!(history.len(), 3);
        assert_eq!(pos, 2);
        // Navigate back, then push a new branch: "/b" and "/c" must be dropped.
        pos -= 1;
        push_path_history(&mut history, &mut pos, PathBuf::from("/d"));
        assert_eq!(
            history,
            vec![
                PathBuf::from("/a"),
                PathBuf::from("/b"),
                PathBuf::from("/d")
            ]
        );
        assert_eq!(pos, 2);
    }

    #[test]
    fn light_ramp_matches_opencode_tokens() {
        // The default light theme must reproduce OpenCode's light design tokens.
        assert_eq!(light_gray_from_luminance(8), 250); // bg-deep   → #fafafa
        assert_eq!(light_gray_from_luminance(21), 252); // surface   → #fcfcfc
        assert_eq!(light_gray_from_luminance(38), 229); // border    → #e5e5e5
        assert_eq!(light_gray_from_luminance(160), 111); // fg-muted → #6f6f6f
        assert_eq!(light_gray_from_luminance(237), 23); // fg        → #171717
                                                        // Raised surfaces stay lifted above the background (OpenCode lifts
                                                        // #fcfcfc above #fafafa) instead of collapsing to the same gray.
        assert!(light_gray_from_luminance(21) > light_gray_from_luminance(8));
        // Endpoints stay in a clean near-white / near-black band.
        assert_eq!(light_gray_from_luminance(0), 251);
        assert_eq!(light_gray_from_luminance(255), 20);
    }
}
