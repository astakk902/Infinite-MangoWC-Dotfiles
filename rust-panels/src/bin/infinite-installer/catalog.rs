//! Application catalog and package-name resolution for every supported
//! package manager.  `-` in an override means "no package for this manager".

use super::detect::EnvInfo;

pub struct GroupDef {
    pub id: &'static str,
    pub title: &'static str,
    pub desc: &'static str,
    /// Whether a "default app" can be chosen for this group.
    pub select_default: bool,
}

pub const GROUPS: &[GroupDef] = &[
    GroupDef { id: "terminal", title: "Terminal", desc: "Emulador de terminal padrão", select_default: true },
    GroupDef { id: "launcher", title: "Launcher", desc: "Menu de aplicativos", select_default: true },
    GroupDef { id: "browser", title: "Navegador", desc: "Navegador web padrão", select_default: true },
    GroupDef { id: "files", title: "Arquivos", desc: "Gerenciador de arquivos padrão", select_default: true },
    GroupDef { id: "editor", title: "Editor", desc: "Editor de texto/código padrão", select_default: true },
    GroupDef { id: "music", title: "Música", desc: "Player de música padrão", select_default: true },
    GroupDef { id: "video", title: "Vídeo", desc: "Player de vídeo padrão", select_default: true },
    GroupDef { id: "image", title: "Imagem", desc: "Visualizador de imagens padrão", select_default: true },
    GroupDef { id: "screenshot", title: "Captura", desc: "Captura de tela padrão", select_default: true },
    GroupDef { id: "base", title: "Base e áudio", desc: "Bibliotecas, PipeWire, brilho e wallpaper", select_default: false },
    GroupDef { id: "tools", title: "Ferramentas", desc: "Utilitários usados pelo shell", select_default: false },
    GroupDef { id: "network", title: "Rede e Bluetooth", desc: "Conexão, energia e periféricos", select_default: false },
    GroupDef { id: "dev", title: "Compilação (opcional)", desc: "Compiladores C (glibc/musl) e build", select_default: false },
];


pub struct AppDef {
    pub id: &'static str,
    pub name: &'static str,
    pub group: &'static str,
    /// `cmd:foot`, `lib:libdbus-1.so.3` or `path:~/...`
    pub check: &'static str,
    pub base: &'static str,
    /// (manager or "manager:distro_id", packages)
    pub overrides: &'static [(&'static str, &'static str)],
    pub default: bool,
    pub desc: &'static str,
}

macro_rules! app {
    ($id:expr, $name:expr, $group:expr, $check:expr, $base:expr, $default:expr, $desc:expr) => {
        AppDef {
            id: $id,
            name: $name,
            group: $group,
            check: $check,
            base: $base,
            overrides: &[],
            default: $default,
            desc: $desc,
        }
    };
    ($id:expr, $name:expr, $group:expr, $check:expr, $base:expr, $default:expr, $desc:expr, $ov:expr) => {
        AppDef {
            id: $id,
            name: $name,
            group: $group,
            check: $check,
            base: $base,
            overrides: $ov,
            default: $default,
            desc: $desc,
        }
    };
}

pub const APPS: &[AppDef] = &[
    // ------------------------------ terminal ------------------------------
    app!("foot", "Foot", "terminal", "cmd:foot", "foot", true, "Terminal Wayland leve (padrão)"),
    app!("alacritty", "Alacritty", "terminal", "cmd:alacritty", "alacritty", false, "Terminal GPU em Rust", &[("emerge", "x11-terms/alacritty")]),
    app!("kitty", "Kitty", "terminal", "cmd:kitty", "kitty", false, "Terminal GPU com abas", &[("apk", "kitty")]),
    app!("wezterm", "WezTerm", "terminal", "cmd:wezterm", "wezterm", false, "Terminal GPU com multiplexação", &[("apt", "wezterm"), ("emerge", "x11-terms/wezterm")]),
    // ------------------------------ launcher ------------------------------
    app!("fuzzel", "Fuzzel", "launcher", "cmd:fuzzel", "fuzzel", true, "Launcher Wayland leve (padrão)"),
    app!("wofi", "Wofi", "launcher", "cmd:wofi", "wofi", false, "Launcher GTK configurável"),
    app!("rofi", "Rofi (Wayland)", "launcher", "cmd:rofi", "rofi", false, "Launcher clássico com modo Wayland", &[("pacman", "rofi-wayland"), ("emerge", "x11-misc/rofi")]),
    app!("tofi", "Tofi", "launcher", "cmd:tofi", "tofi", false, "Launcher minimalista", &[("emerge", "-")]),
    // ------------------------------ browser -------------------------------
    app!("firefox", "Firefox", "browser", "cmd:firefox", "firefox", true, "Navegador web (suporta Pywalfox)", &[("apt:debian", "firefox-esr"), ("apt:devuan", "firefox-esr"), ("emerge", "www-client/firefox")]),
    app!("chromium", "Chromium", "browser", "cmd:chromium", "chromium", false, "Navegador web livre", &[("apt:ubuntu", "chromium-browser"), ("emerge", "www-client/chromium")]),
    app!("qutebrowser", "qutebrowser", "browser", "cmd:qutebrowser", "qutebrowser", false, "Navegador com atalhos Vim", &[("emerge", "www-client/qutebrowser")]),
    // ------------------------------- files --------------------------------
    app!("thunar", "Thunar", "files", "cmd:thunar", "thunar", true, "Gerenciador de arquivos leve (padrão)", &[("emerge", "xfce-base/thunar")]),
    app!("dolphin", "Dolphin", "files", "cmd:dolphin", "dolphin", false, "Gerenciador de arquivos KDE", &[("emerge", "kde-apps/dolphin")]),
    app!("nautilus", "Nautilus", "files", "cmd:nautilus", "nautilus", false, "Gerenciador de arquivos GNOME"),
    // ------------------------------- editor -------------------------------
    app!("neovim", "Neovim", "editor", "cmd:nvim", "neovim", true, "Editor de texto moderno (padrão)", &[("apt", "neovim"), ("apk", "neovim"), ("emerge", "app-editors/neovim"), ("eopkg", "neovim")]),
    app!("helix", "Helix", "editor", "cmd:hx", "helix", false, "Editor modal em Rust", &[("apt", "helix"), ("emerge", "app-editors/helix")]),
    app!("micro", "Micro", "editor", "cmd:micro", "micro", false, "Editor de terminal simples", &[("apt", "micro"), ("emerge", "app-editors/micro")]),
    // ------------------------------- music --------------------------------
    app!("lollypop", "Lollypop", "music", "cmd:lollypop", "lollypop", false, "Player de música GTK", &[("emerge", "media-sound/lollypop")]),
    app!("mpv", "mpv (música)", "music", "cmd:mpv", "mpv", true, "Player leve para áudio e vídeo (padrão)", &[("emerge", "media-video/mpv")]),
    app!("cmus", "cmus", "music", "cmd:cmus", "cmus", false, "Player de música no terminal", &[("emerge", "media-sound/cmus"), ("eopkg", "cmus")]),
    // ------------------------------- video --------------------------------
    app!("mpv-video", "mpv", "video", "cmd:mpv", "mpv", true, "Player de vídeo leve (padrão)", &[("emerge", "media-video/mpv")]),
    app!("vlc", "VLC", "video", "cmd:vlc", "vlc", false, "Player multimídia completo", &[("emerge", "media-video/vlc")]),
    // ------------------------------- image --------------------------------
    app!("imv", "imv", "image", "cmd:imv", "imv", true, "Visualizador de imagens Wayland (padrão)", &[("emerge", "media-gfx/imv")]),
    app!("swayimg", "Swayimg", "image", "cmd:swayimg", "swayimg", false, "Visualizador de imagens leve", &[("emerge", "media-gfx/swayimg")]),
    // ----------------------------- screenshot -----------------------------
    app!("grim", "Grim", "screenshot", "cmd:grim", "grim", true, "Captura de tela Wayland (padrão)", &[("emerge", "gui-apps/grim")]),
    app!("slurp", "Slurp", "screenshot", "cmd:slurp", "slurp", true, "Seleção de região para captura", &[("emerge", "gui-apps/slurp")]),
    app!("flameshot", "Flameshot", "screenshot", "cmd:flameshot", "flameshot", false, "Captura com anotações"),
    // -------------------------------- base --------------------------------
    app!("dbus-lib", "D-Bus (runtime)", "base", "lib:libdbus-1.so.3", "dbus", true, "Necessário para MPRIS/música", &[("apt", "libdbus-1-3"), ("dnf", "dbus-libs"), ("zypper", "libdbus-1-3"), ("apk", "dbus-libs"), ("xbps", "dbus"), ("emerge", "sys-apps/dbus"), ("eopkg", "dbus"), ("nix", "dbus")]),
    app!("wayland-client", "Wayland (cliente)", "base", "lib:libwayland-client.so.0", "wayland", true, "Biblioteca cliente Wayland", &[("apt", "libwayland-client0"), ("dnf", "libwayland-client"), ("zypper", "libwayland-client0"), ("apk", "wayland-libs-client"), ("xbps", "libwayland-client"), ("emerge", "dev-libs/wayland"), ("eopkg", "libwayland-client"), ("nix", "wayland")]),
    app!("awww", "awww", "base", "cmd:awww", "awww", true, "Daemon de wallpaper animado", &[("apt", "awww"), ("dnf", "awww"), ("apk", "awww"), ("zypper", "awww"), ("emerge", "-")]),
    app!("pipewire", "PipeWire + WirePlumber", "base", "cmd:wpctl", "pipewire wireplumber", true, "Áudio, equalizer e visualizador", &[("pacman", "pipewire pipewire-pulse pipewire-audio wireplumber"), ("apt", "pipewire pipewire-pulse wireplumber"), ("dnf", "pipewire pipewire-pulseaudio wireplumber"), ("zypper", "pipewire pipewire-pulseaudio wireplumber"), ("apk", "pipewire pipewire-pulse wireplumber"), ("xbps", "pipewire wireplumber"), ("emerge", "media-video/pipewire media-video/wireplumber"), ("eopkg", "pipewire wireplumber"), ("nix", "pipewire wireplumber")]),
    app!("brightnessctl", "brightnessctl", "base", "cmd:brightnessctl", "brightnessctl", true, "Controle de brilho da tela", &[("emerge", "app-misc/brightnessctl")]),
    app!("pavucontrol", "pavucontrol", "base", "cmd:pavucontrol", "pavucontrol", false, "Mixer gráfico opcional", &[("emerge", "media-sound/pavucontrol")]),
    // ------------------------------- tools --------------------------------
    app!("cava", "Cava", "tools", "cmd:cava", "cava", true, "Visualizador de áudio do painel", &[("emerge", "media-sound/cava")]),
    app!("matugen", "Matugen", "tools", "cmd:matugen", "matugen", true, "Paletas Material You a partir do wallpaper", &[("emerge", "-"), ("eopkg", "-")]),
    app!("curl", "curl", "tools", "cmd:curl", "curl", true, "Download de capas, clima e loja", &[("emerge", "net-misc/curl"), ("eopkg", "curl")]),
    app!("jq", "jq", "tools", "cmd:jq", "jq", true, "Processamento de JSON", &[("emerge", "app-misc/jq"), ("eopkg", "jq")]),
    app!("ffmpeg", "ffmpeg", "tools", "cmd:ffmpeg", "ffmpeg", true, "Quadros de wallpapers em vídeo", &[("dnf", "ffmpeg-free"), ("emerge", "media-video/ffmpeg")]),
    app!("imagemagick", "ImageMagick", "tools", "cmd:convert", "imagemagick", true, "Utilitários de imagem (convert)", &[("dnf", "ImageMagick"), ("zypper", "ImageMagick"), ("emerge", "media-gfx/imagemagick"), ("eopkg", "imagemagick")]),
    app!("wl-clipboard", "wl-clipboard", "tools", "cmd:wl-copy", "wl-clipboard", true, "Copiar/colar no Wayland", &[("emerge", "gui-apps/wl-clipboard")]),
    app!("libnotify", "libnotify", "tools", "cmd:notify-send", "libnotify", true, "Notificações desktop", &[("apt", "libnotify-bin"), ("zypper", "libnotify-tools"), ("apk", "libnotify"), ("xbps", "libnotify"), ("emerge", "x11-libs/libnotify"), ("eopkg", "libnotify")]),
    app!("util-linux", "util-linux (flock)", "tools", "cmd:flock", "util-linux", false, "Serialização de Matugen e scripts", &[("apk", "util-linux-misc"), ("emerge", "sys-apps/util-linux")]),
    app!("upower", "UPower", "tools", "cmd:upower", "upower", false, "Informações de bateria/energia", &[("emerge", "sys-power/upower")]),
    // ------------------------------ network -------------------------------
    app!("networkmanager", "NetworkManager", "network", "cmd:nmcli", "networkmanager", false, "Wi-Fi pelo painel (nmcli)", &[("apt", "network-manager"), ("dnf", "NetworkManager"), ("zypper", "NetworkManager"), ("apk", "networkmanager"), ("xbps", "NetworkManager"), ("emerge", "net-misc/networkmanager"), ("eopkg", "network-manager"), ("nix", "networkmanager")]),
    app!("iwd", "iwd", "network", "cmd:iwctl", "iwd", false, "Alternativa leve ao NetworkManager", &[("emerge", "net-wireless/iwd")]),
    app!("bluez", "BlueZ (bluetoothctl)", "network", "cmd:bluetoothctl", "bluez", false, "Energia e conexões Bluetooth", &[("pacman", "bluez bluez-utils"), ("dnf", "bluez"), ("zypper", "bluez"), ("apk", "bluez"), ("xbps", "bluez"), ("emerge", "net-wireless/bluez"), ("eopkg", "bluez"), ("nix", "bluez")]),
    app!("power-profiles-daemon", "Power Profiles Daemon", "network", "cmd:powerprofilesctl", "power-profiles-daemon", false, "Perfis de energia do sistema", &[("apt", "power-profiles-daemon"), ("dnf", "power-profiles-daemon"), ("zypper", "power-profiles-daemon"), ("apk", "power-profiles-daemon"), ("emerge", "sys-power/power-profiles-daemon"), ("nix", "power-profiles-daemon")]),
    app!("tlp", "TLP", "network", "cmd:tlp", "tlp", false, "Economia de energia avançada (laptops)", &[("emerge", "sys-power/tlp")]),
    // -------------------------------- dev ---------------------------------
    app!("gcc", "GCC (glibc)", "dev", "cmd:gcc", "gcc", false, "Compilador C do sistema", &[("pacman", "gcc"), ("dnf", "gcc"), ("zypper", "gcc"), ("apk", "gcc"), ("xbps", "gcc"), ("emerge", "sys-devel/gcc"), ("eopkg", "gcc"), ("nix", "gcc")]),
    app!("clang", "Clang/LLVM", "dev", "cmd:clang", "clang", false, "Compilador C alternativo", &[("apt", "clang"), ("dnf", "clang"), ("zypper", "clang"), ("apk", "clang"), ("xbps", "clang"), ("emerge", "sys-devel/clang"), ("nix", "clang")]),
    app!("musl", "musl (musl-gcc)", "dev", "cmd:musl-gcc", "musl-tools", false, "Compilação estática com musl", &[("pacman", "musl"), ("apt", "musl-tools"), ("dnf", "musl-gcc"), ("zypper", "musl-gcc"), ("apk", "musl-dev"), ("xbps", "musl-devel"), ("emerge", "sys-libs/musl"), ("nix", "musl")]),
    app!("make", "make", "dev", "cmd:make", "make", false, "Automação de build", &[("pacman", "make"), ("apt", "make"), ("dnf", "make"), ("zypper", "make"), ("apk", "make"), ("xbps", "make"), ("emerge", "sys-devel/make"), ("nix", "gnumake")]),
    app!("pkgconf", "pkg-config", "dev", "cmd:pkg-config", "pkgconf", false, "Descoberta de bibliotecas", &[("apt", "pkg-config"), ("dnf", "pkgconf-pkg-config"), ("zypper", "pkgconf-pkg-config"), ("apk", "pkgconf"), ("xbps", "pkgconf"), ("emerge", "dev-util/pkgconf"), ("nix", "pkg-config")]),
    app!("rust", "Rust (rustc/cargo)", "dev", "cmd:cargo", "rust", false, "Build do shell e utilitários", &[("apt", "cargo rustc"), ("dnf", "cargo rustc"), ("zypper", "cargo rustc"), ("apk", "cargo rust"), ("xbps", "cargo rust"), ("emerge", "dev-lang/rust"), ("nix", "cargo rustc")]),
];

pub fn app_by_id(id: &str) -> Option<&'static AppDef> {
    APPS.iter().find(|a| a.id == id || a.name.eq_ignore_ascii_case(id))
}

pub fn apps_in_group(group: &str) -> Vec<&'static AppDef> {
    APPS.iter().filter(|a| a.group == group).collect()
}

pub fn default_app(group: &str) -> Option<&'static AppDef> {
    APPS.iter().find(|a| a.group == group && a.default)
}

/// Returns the package specification (space separated) or `None` when the
/// package manager has no mapping for this app.
pub fn package_spec(env: &EnvInfo, def: &AppDef) -> Option<String> {
    let mgr = env.pkg.id();
    if mgr == "desconhecido" {
        return None;
    }
    let distro_key = format!("{mgr}:{}", env.distro_id);
    let mut spec = def.base;
    let mut matched = false;
    for (key, val) in def.overrides {
        if *key == distro_key {
            spec = *val;
            matched = true;
            break;
        }
    }
    if !matched {
        // Family key fallback (e.g. `apt:debian` matches Devuan via family).
        let fam_key = format!("{mgr}:{}", env.family);
        for (key, val) in def.overrides {
            if *key == mgr {
                spec = *val;
                matched = true;
                break;
            }
        }
        if !matched {
            for (key, val) in def.overrides {
                if *key == fam_key {
                    spec = *val;
                    break;
                }
            }
        }
    }
    if spec.trim().is_empty() || spec.trim() == "-" {
        return None;
    }
    Some(spec.to_string())
}

pub fn app_packages(env: &EnvInfo, def: &AppDef) -> Option<Vec<String>> {
    let spec = package_spec(env, def)?;
    let mut out: Vec<String> = Vec::new();
    for tok in spec.split_whitespace() {
        if !out.iter().any(|x| x == tok) {
            out.push(tok.to_string());
        }
    }
    Some(out)
}

pub fn app_installed(env: &EnvInfo, def: &AppDef) -> bool {
    super::detect::is_installed(env, def.check)
}

