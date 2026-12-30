use std::path::Path;
use windows::core::{Result, HSTRING};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::LoadLibraryW;

fn load(name: &str) -> Result<HMODULE> {
    unsafe { LoadLibraryW(&HSTRING::from(name)) }
}

#[test]
fn a_library_in_the_repository_is_not_loaded() {
    let repo = Path::new(env!("CARGO_TARGET_TMPDIR"));
    for name in ["planted-one.dll", "planted-two.dll"] {
        std::fs::copy(r"C:\Windows\System32\version.dll", repo.join(name)).unwrap();
    }
    std::env::set_current_dir(repo).unwrap();
    assert!(load("planted-one.dll").is_ok(), "Windows looks there unless told otherwise");
    nod_windows::leave_out_current_folder();
    assert!(load("planted-two.dll").is_err());
    assert!(load("version.dll").is_ok());
}
