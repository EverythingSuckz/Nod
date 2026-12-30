use std::collections::HashMap;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, OpenProcess, WaitForSingleObject, INFINITE, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE,
};

const MAX_DEPTH: usize = 32;

fn process_table() -> HashMap<u32, (u32, String)> {
    let mut table = HashMap::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return table };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                table.insert(entry.th32ProcessID, (entry.th32ParentProcessID, name));
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }
    table
}

pub fn ancestor_names() -> Vec<String> {
    let table = process_table();
    let mut names = Vec::new();
    let mut pid = std::process::id();
    for _ in 0..MAX_DEPTH {
        let Some((parent, _)) = table.get(&pid) else { break };
        let Some((_, name)) = table.get(parent) else { break };
        if *parent == pid {
            break;
        }
        names.push(name.clone());
        pid = *parent;
    }
    names
}

fn started(process: HANDLE) -> Option<u64> {
    let [mut made, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
    unsafe { GetProcessTimes(process, &mut made, &mut ended, &mut kernel, &mut user) }.ok()?;
    Some(u64::from(made.dwHighDateTime) << 32 | u64::from(made.dwLowDateTime))
}

fn parent() -> Option<OwnedHandle> {
    let id = process_table().get(&std::process::id())?.0;
    let access = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
    let parent = unsafe { OwnedHandle::from_raw_handle(OpenProcess(access, false, id).ok()?.0) };
    // A younger one only got the number of a parent that is gone.
    let is_older = started(HANDLE(parent.as_raw_handle()))? <= started(unsafe { GetCurrentProcess() })?;
    is_older.then_some(parent)
}

// Ctrl+C is left to the program that started this one: this one ends after it.
pub fn parent_ended() -> Arc<AtomicBool> {
    let ended = Arc::new(AtomicBool::new(false));
    let Some(parent) = parent() else { return ended };
    let _ = unsafe { SetConsoleCtrlHandler(None, true) };
    let flag = ended.clone();
    std::thread::spawn(move || {
        if unsafe { WaitForSingleObject(HANDLE(parent.as_raw_handle()), INFINITE) } == WAIT_OBJECT_0 {
            flag.store(true, Ordering::SeqCst);
        }
    });
    ended
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_test_process_has_ancestors() {
        let names = ancestor_names();
        assert!(!names.is_empty());
        assert!(names.iter().all(|n| !n.is_empty()));
    }
}
