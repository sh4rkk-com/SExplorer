#![allow(dead_code)]

use std::path::PathBuf;

pub fn missing_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("eden-test-missing-{}-{name}", std::process::id()))
}

pub fn init_com() {
    #[cfg(windows)]
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
        );
    }
}

/* The path of a Windows example on the system the tests run on: C:\\a\\b, or /C/a/b. */
pub fn local_path(example: &str) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(example)
    } else {
        PathBuf::from(format!("/{}", example.replace(':', "").replace('\\', "/")))
    }
}

/* The same folder as someone might type it: in capitals where case does not matter, and
with a separator at the end. */
pub fn retyped(example: &str) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(format!("{}\\", example.to_uppercase()))
    } else {
        PathBuf::from(format!("{}/", local_path(example).display()))
    }
}

/* An empty folder that is gone again after the test, also when that fails. */
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Self {
        let dir = missing_path(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    pub fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join(name)).unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/* A bin that a test left empty on a drive; one with something in it stays. */
#[cfg(not(windows))]
pub fn remove_empty_bin(top: &std::path::Path) {
    for entry in std::fs::read_dir(top).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(".Trash-") {
            let bin = entry.path();
            for dir in [&bin.join("files"), &bin.join("info"), &bin] {
                let _ = std::fs::remove_dir(dir);
            }
        }
    }
}
