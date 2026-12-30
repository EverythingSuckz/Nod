pub mod cred;
pub mod hello;
pub mod presence;
pub mod procs;

use windows::core::w;
use windows::Win32::System::LibraryLoader::SetDllDirectoryW;

// Git starts Nod inside the repository, and Windows would look for a missing library there too.
pub fn leave_out_current_folder() {
    let _ = unsafe { SetDllDirectoryW(w!("")) };
}

pub fn pc_name() -> String {
    std::env::var("COMPUTERNAME").ok().filter(|name| !name.is_empty()).unwrap_or_else(|| "This PC".into())
}
