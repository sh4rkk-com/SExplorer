/* SExplorer: reads Windows' own Quick access list (pinned + frequent folders),
the same list Explorer shows in its navigation pane. Read-only. */

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone, Debug)]
pub struct QuickAccessItem {
    pub name: String,
    /* File-system path, or a shell parsing name such as `::{645FF040-...}`. */
    pub path: PathBuf,
    pub pinned: bool,
}

#[derive(Default)]
struct State {
    items: Vec<QuickAccessItem>,
    loading: bool,
    loaded: bool,
}

fn state() -> &'static Arc<Mutex<State>> {
    static STATE: OnceLock<Arc<Mutex<State>>> = OnceLock::new();
    STATE.get_or_init(|| Arc::new(Mutex::new(State::default())))
}

/* Returns the cached list, starting a background load on first use. */
pub fn items(ctx: &eframe::egui::Context) -> Vec<QuickAccessItem> {
    let st = state();
    let (start, items) = {
        let mut guard = match st.lock() {
            Ok(g) => g,
            Err(_) => return Vec::new(),
        };
        let start = !guard.loaded && !guard.loading;
        if start {
            guard.loading = true;
        }
        (start, guard.items.clone())
    };
    if start {
        let st = st.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let list = load().unwrap_or_default();
            if let Ok(mut guard) = st.lock() {
                guard.items = list;
                guard.loading = false;
                guard.loaded = true;
            }
            ctx.request_repaint();
        });
    }
    items
}

/* Forces a reload next time `items` is called (after pin/unpin). */
pub fn invalidate() {
    if let Ok(mut guard) = state().lock() {
        guard.loaded = false;
    }
}

#[cfg(windows)]
fn load() -> windows::core::Result<Vec<QuickAccessItem>> {
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::System::SystemServices::{SFGAO_FILESYSTEM, SFGAO_FOLDER};
    use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, IEnumShellItems, IShellItem, IShellItem2, SHCreateItemFromParsingName,
        SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY,
    };
    use windows::core::{Interface, w};

    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _guard = scopeguard(hr.is_ok(), || CoUninitialize());

        let root: IShellItem = SHCreateItemFromParsingName(
            w!("shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}"),
            None,
        )?;
        let enumerator: IEnumShellItems = root.BindToHandler(None, &BHID_EnumItems)?;

        let mut pinned_key = PROPERTYKEY::default();
        let have_pinned_key =
            PSGetPropertyKeyFromName(w!("System.Home.IsPinned"), &mut pinned_key).is_ok();

        let mut pinned = Vec::new();
        let mut frequent = Vec::new();
        loop {
            let mut fetched = 0u32;
            let mut slot: [Option<IShellItem>; 1] = [None];
            if enumerator.Next(&mut slot, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = slot[0].take() else { break };

            // Folders only (Quick access also lists recent files).
            let attrs = item
                .GetAttributes(SFGAO_FOLDER | SFGAO_FILESYSTEM)
                .unwrap_or_default();
            if (attrs & SFGAO_FOLDER).0 == 0 {
                continue;
            }

            let take = |p: windows::core::PWSTR| {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const _));
                s
            };
            let name = item
                .GetDisplayName(SIGDN_NORMALDISPLAY)
                .map(take)
                .unwrap_or_default();
            let path = match item.GetDisplayName(SIGDN_FILESYSPATH) {
                Ok(p) => take(p),
                Err(_) => item
                    .GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING)
                    .map(take)
                    .unwrap_or_default(),
            };
            if path.is_empty() {
                continue;
            }
            let path_buf = PathBuf::from(&path);
            // Archives (zip) report as folders; Explorer's pane skips them.
            let is_virtual = path.starts_with("::");
            if !is_virtual && !path_buf.is_dir() {
                continue;
            }

            let is_pinned = have_pinned_key
                && item
                    .cast::<IShellItem2>()
                    .ok()
                    .and_then(|i2| i2.GetBool(&pinned_key).ok())
                    .map(|b| b.as_bool())
                    .unwrap_or(false);

            let entry = QuickAccessItem {
                name,
                path: path_buf,
                pinned: is_pinned,
            };
            if is_pinned {
                pinned.push(entry);
            } else {
                frequent.push(entry);
            }
        }
        pinned.extend(frequent);
        Ok(pinned)
    }
}

#[cfg(not(windows))]
fn load() -> Result<Vec<QuickAccessItem>, ()> {
    Ok(Vec::new())
}

/* Runs `f` on drop when `active` is true. */
fn scopeguard<F: FnOnce()>(active: bool, f: F) -> impl Drop {
    struct Guard<F: FnOnce()>(Option<F>);
    impl<F: FnOnce()> Drop for Guard<F> {
        fn drop(&mut self) {
            if let Some(f) = self.0.take() {
                f();
            }
        }
    }
    Guard(if active { Some(f) } else { None })
}

/* Pins or unpins a folder through Windows' own "pintohome" / "unpinfromhome"
verbs, so the change is the one Explorer makes and both apps share the list. */
#[cfg(windows)]
pub fn set_pinned(path: &std::path::Path, pinned: bool) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::UI::Shell::{
        SEE_MASK_FLAG_NO_UI, SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows::core::PCWSTR;

    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let file = wide(path.as_os_str());
    let verb = wide(std::ffi::OsStr::new("pintohome"));
    let result = unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _guard = scopeguard(hr.is_ok(), || CoUninitialize());
        /* Windows offers "unpinfromhome" only on the item inside Quick access. */
        if !pinned {
            let result = unpin_quick_access_item(path);
            invalidate();
            return result.map_err(|e| std::io::Error::other(e.to_string()));
        }
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_INVOKEIDLIST | SEE_MASK_FLAG_NO_UI,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            nShow: 1,
            ..Default::default()
        };
        ShellExecuteExW(&mut info)
    };
    invalidate();
    result.map_err(|e| std::io::Error::other(e.to_string()))
}

#[cfg(windows)]
unsafe fn unpin_quick_access_item(path: &std::path::Path) -> windows::core::Result<()> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, IEnumShellItems, IShellItem, SEE_MASK_FLAG_NO_UI, SEE_MASK_INVOKEIDLIST,
        SHCreateItemFromParsingName, SHELLEXECUTEINFOW, SIGDN_FILESYSPATH, ShellExecuteExW,
    };
    use windows::core::w;

    unsafe {
        let root: IShellItem = SHCreateItemFromParsingName(
            w!("shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}"),
            None,
        )?;
        let enumerator: IEnumShellItems = root.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut fetched = 0u32;
            let mut slot: [Option<IShellItem>; 1] = [None];
            if enumerator.Next(&mut slot, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = slot[0].take() else { break };
            let Ok(name) = item.GetDisplayName(SIGDN_FILESYSPATH) else {
                continue;
            };
            let item_path = name.to_string().unwrap_or_default();
            CoTaskMemFree(Some(name.0 as *const _));
            if !std::ffi::OsStr::new(&item_path).eq_ignore_ascii_case(path.as_os_str()) {
                continue;
            }
            let pidl = windows::Win32::UI::Shell::SHGetIDListFromObject(&item)?;
            let _pidl_guard = scopeguard(true, || CoTaskMemFree(Some(pidl as *const _)));
            let mut info = SHELLEXECUTEINFOW {
                cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_INVOKEIDLIST | SEE_MASK_FLAG_NO_UI,
                lpVerb: w!("unpinfromhome"),
                lpIDList: pidl as *mut _,
                nShow: 1,
                ..Default::default()
            };
            return ShellExecuteExW(&mut info);
        }
        Err(windows::core::Error::from(
            windows::Win32::Foundation::E_INVALIDARG,
        ))
    }
}

#[cfg(not(windows))]
pub fn set_pinned(_path: &std::path::Path, _pinned: bool) -> std::io::Result<()> {
    Err(std::io::Error::other("Quick access is Windows only"))
}

pub fn is_pinned(path: &std::path::Path) -> bool {
    state().lock().is_ok_and(|g| {
        g.items
            .iter()
            .any(|i| i.pinned && i.path.as_os_str().eq_ignore_ascii_case(path.as_os_str()))
    })
}

#[derive(Clone, Debug)]
pub struct RecentFile {
    pub path: PathBuf,
    /* When the file was last opened (the Recent shortcut's write time). */
    pub accessed: std::time::SystemTime,
}

/* Windows' Recent files, newest first: the targets of the shortcuts the shell
keeps in the Recent folder, files only, as Explorer's Home lists them.
Resolving the shortcuts touches every target and can take hundreds of
milliseconds, so it runs on a worker thread; Home draws the last list (empty
at first) and is repainted when a fresh one arrives. */
pub fn recent_files(ctx: &eframe::egui::Context, limit: usize) -> Vec<RecentFile> {
    #[derive(Default)]
    struct Recent {
        list: Vec<RecentFile>,
        fetched: Option<std::time::Instant>,
        loading: bool,
    }
    static CACHE: OnceLock<Arc<Mutex<Recent>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let (start, list) = {
        let Ok(mut guard) = cache.lock() else {
            return Vec::new();
        };
        let stale = guard.fetched.is_none_or(|at| at.elapsed().as_secs() >= 30);
        let start = stale && !guard.loading;
        if start {
            guard.loading = true;
        }
        (start, guard.list.iter().take(limit).cloned().collect())
    };
    if start {
        let cache = cache.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let list = load_recent_files();
            if let Ok(mut guard) = cache.lock() {
                guard.list = list;
                guard.fetched = Some(std::time::Instant::now());
                guard.loading = false;
            }
            ctx.request_repaint();
        });
    }
    list
}

fn load_recent_files() -> Vec<RecentFile> {
    #[cfg(windows)]
    {
        use windows::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
        };
        let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        let list = collect_recent_files();
        if initialized {
            unsafe { CoUninitialize() };
        }
        list
    }
    #[cfg(not(windows))]
    collect_recent_files()
}

fn collect_recent_files() -> Vec<RecentFile> {
    let Some(dir) = dirs::data_dir().map(|d| d.join("Microsoft\\Windows\\Recent")) else {
        return Vec::new();
    };
    let mut links: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&dir)
        .map(|it| {
            it.filter_map(|e| e.ok())
                .filter(|e| {
                    e.path()
                        .extension()
                        .is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
                })
                .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
                .collect()
        })
        .unwrap_or_default();
    links.sort_by(|a, b| b.0.cmp(&a.0));
    let mut seen = std::collections::HashSet::new();
    links
        .into_iter()
        .filter_map(|(accessed, link)| {
            let target = crate::core::utils::files::resolve_shortcut_target(&link)?;
            (target.is_file() && seen.insert(target.clone())).then_some(RecentFile {
                path: target,
                accessed,
            })
        })
        .take(50)
        .collect()
}
