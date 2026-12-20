use std::env;
use std::path::{Path, PathBuf};

pub const CONTENT_DIR_ENV: &str = "CELL_CONTENT_DIR";
pub const USER_CONTENT_DIR_ENV: &str = "CELL_USER_CONTENT_DIR";
const CONTENT_DIR_NAME: &str = "cell_content";
const ROOT_MANIFEST_FILE: &str = "manifest.json";

/// 内容挂载层级。
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ContentLayer {
    Bundled,
    User,
}

/// 已解析的外部内容根目录集合。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ResolvedContentRoots {
    pub bundled: Option<PathBuf>,
    pub user: Option<PathBuf>,
}

/// 跨平台外部内容目录定位器。
#[derive(Clone, Debug, Default)]
pub struct ContentRootLocator;

impl ContentRootLocator {
    /// 按标准优先级发现安装包只读层（Bundled）与用户可写层（User）。
    pub fn discover() -> ResolvedContentRoots {
        ResolvedContentRoots {
            bundled: Self::discover_bundled_root(),
            user: Self::discover_user_root(),
        }
    }

    /// 发现安装包只读层根目录：
    /// 1. 环境变量 `CELL_CONTENT_DIR`
    /// 2. 平台安装目录（macOS `.app/Contents/Resources/cell_content`，Windows/Linux `<exe>/resources/cell_content` 或 `<exe>/cell_content`）
    /// 3. Linux XDG 系统目录 `/usr/share/cell/cell_content`
    /// 4. 开发期源码工作区回退（向上查找 `cell_content/manifest.json`）
    pub fn discover_bundled_root() -> Option<PathBuf> {
        if let Some(raw) = env::var_os(CONTENT_DIR_ENV) {
            let path = PathBuf::from(raw);
            if Self::is_valid_content_root(&path) {
                return Some(normalize_existing(path));
            }
            // 显式指定但无效时不再静默落回工作区，便于测试与排错。
            return None;
        }

        if let Ok(exe) = env::current_exe() {
            if let Some(exe_dir) = exe.parent() {
                // macOS .app: <App>.app/Contents/MacOS/<bin> -> <App>.app/Contents/Resources/cell_content
                let macos_resources = exe_dir.join("../Resources").join(CONTENT_DIR_NAME);
                if Self::is_valid_content_root(&macos_resources) {
                    return Some(normalize_existing(macos_resources));
                }
                // Windows / Linux 标准发布目录
                for candidate in [
                    exe_dir.join("resources").join(CONTENT_DIR_NAME),
                    exe_dir.join(CONTENT_DIR_NAME),
                ] {
                    if Self::is_valid_content_root(&candidate) {
                        return Some(normalize_existing(candidate));
                    }
                }
            }
        }

        #[cfg(target_os = "linux")]
        {
            let xdg_system = PathBuf::from("/usr/share/cell").join(CONTENT_DIR_NAME);
            if Self::is_valid_content_root(&xdg_system) {
                return Some(normalize_existing(xdg_system));
            }
        }

        // 开发期工作区回退：从当前工作目录、可执行文件目录及编译期路径向上搜索。
        if let Ok(cwd) = env::current_dir() {
            if let Some(found) = Self::find_in_ancestors(&cwd) {
                return Some(normalize_existing(found));
            }
        }
        if let Ok(exe) = env::current_exe() {
            if let Some(exe_dir) = exe.parent() {
                if let Some(found) = Self::find_in_ancestors(exe_dir) {
                    return Some(normalize_existing(found));
                }
            }
        }
        if let Some(found) = Self::find_in_ancestors(Path::new(env!("CARGO_MANIFEST_DIR"))) {
            return Some(normalize_existing(found));
        }

        None
    }

    /// 发现用户共享库层目录（可写，不一定已创建）。
    pub fn discover_user_root() -> Option<PathBuf> {
        if let Some(raw) = env::var_os(USER_CONTENT_DIR_ENV) {
            let path = PathBuf::from(raw);
            if !path.as_os_str().is_empty() {
                return Some(path);
            }
        }

        #[cfg(target_os = "macos")]
        {
            return env::var_os("HOME")
                .map(|home| PathBuf::from(home).join("Library/Application Support/Cell/Content"));
        }

        #[cfg(target_os = "windows")]
        {
            return env::var_os("LOCALAPPDATA")
                .map(|dir| PathBuf::from(dir).join("Cell").join("Content"));
        }

        #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
        {
            if let Some(xdg) = env::var_os("XDG_DATA_HOME") {
                if !xdg.is_empty() {
                    return Some(PathBuf::from(xdg).join("cell/content"));
                }
            }
            env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share/cell/content"))
        }
    }

    pub fn is_valid_content_root(path: &Path) -> bool {
        path.is_dir() && path.join(ROOT_MANIFEST_FILE).is_file()
    }

    fn find_in_ancestors(start: &Path) -> Option<PathBuf> {
        for ancestor in start.ancestors() {
            let candidate = ancestor.join(CONTENT_DIR_NAME);
            if Self::is_valid_content_root(&candidate) {
                return Some(candidate);
            }
        }
        None
    }
}

fn normalize_existing(path: PathBuf) -> PathBuf {
    std::fs::canonicalize(&path).unwrap_or(path)
}
