// Opens the real windows on a desktop of their own, where nobody sees them.
use std::path::Path;
use std::time::{Duration, Instant};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, CreateDesktopW, EnumDesktopWindows, DESKTOP_CONTROL_FLAGS, HDESK,
};
use windows::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, TerminateProcess, WaitForSingleObject, CREATE_NO_WINDOW, PROCESS_INFORMATION,
    STARTUPINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowTextW, IsWindowVisible};

const GENERIC_ALL: u32 = 0x1000_0000;

struct Desk {
    handle: HDESK,
    name: String,
}

struct Program(HANDLE);

unsafe extern "system" fn collect(hwnd: HWND, param: LPARAM) -> BOOL {
    let titles = &mut *(param.0 as *mut Vec<String>);
    let mut text = [0u16; 64];
    let length = GetWindowTextW(hwnd, &mut text) as usize;
    if IsWindowVisible(hwnd).as_bool() && length > 0 {
        titles.push(String::from_utf16_lossy(&text[..length]));
    }
    BOOL(1)
}

impl Desk {
    fn new(name: &str) -> Self {
        let name = format!("NodTest{name}{}", std::process::id());
        let handle = unsafe {
            CreateDesktopW(&HSTRING::from(name.as_str()), None, None, DESKTOP_CONTROL_FLAGS(0), GENERIC_ALL, None)
        }
        .unwrap();
        Self { handle, name }
    }

    fn run(&self, home: &Path, line: &str) -> Program {
        let home = home.display();
        let line = format!("cmd /d /c \"set NOD_HOME={home}&& set NOD_SAMPLE=has-key&& {line}\"");
        let mut line: Vec<u16> = line.encode_utf16().chain([0]).collect();
        let mut desk: Vec<u16> = self.name.encode_utf16().chain([0]).collect();
        let start = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desk.as_mut_ptr()),
            ..Default::default()
        };
        let mut made = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessW(
                PCWSTR::null(),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_NO_WINDOW,
                None,
                None,
                &start,
                &mut made,
            )
            .unwrap();
            let _ = CloseHandle(made.hThread);
        }
        Program(made.hProcess)
    }

    fn titles(&self) -> Vec<String> {
        let mut titles: Vec<String> = Vec::new();
        unsafe {
            let _ = EnumDesktopWindows(Some(self.handle), Some(collect), LPARAM(&mut titles as *mut _ as isize));
        }
        titles
    }

    fn wait_for_window(&self) -> bool {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(15) {
            if self.titles().iter().any(|title| title == "Nod") {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseDesktop(self.handle);
        }
    }
}

impl Program {
    fn wait(&self, limit: Duration) -> Option<u32> {
        unsafe {
            if WaitForSingleObject(self.0, limit.as_millis() as u32) != WAIT_OBJECT_0 {
                return None;
            }
            let mut code = 0;
            GetExitCodeProcess(self.0, &mut code).unwrap();
            Some(code)
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        unsafe {
            let _ = TerminateProcess(self.0, 1);
            let _ = CloseHandle(self.0);
        }
    }
}

const NOD: &str = env!("CARGO_BIN_EXE_nod");

fn close_nod(home: &Path) {
    // The windows belong to nod.exe, which cmd waits for.
    let script = format!(
        "Get-CimInstance Win32_Process -Filter \"Name='nod.exe'\" | Where-Object {{ $_.ParentProcessId -and (Get-CimInstance Win32_Process -Filter \"ProcessId=$($_.ParentProcessId)\").CommandLine -like '*{}*' }} | ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force }}",
        home.file_name().unwrap().to_string_lossy()
    );
    let _ = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]).status();
}

#[test]
fn the_app_opens_one_window_and_a_second_start_gives_way_to_it() {
    let home = tempfile::tempdir().unwrap();
    let desk = Desk::new("App");
    let first = desk.run(home.path(), &format!("\"{NOD}\" settings --page devices"));
    let opened = desk.wait_for_window();
    let second = desk.run(home.path(), &format!("\"{NOD}\" settings")).wait(Duration::from_secs(10));
    close_nod(home.path());
    drop(first);
    assert!(opened, "no window appeared");
    assert_eq!(second, Some(0));
}

#[test]
fn the_prompt_opens_and_goes_away_without_an_answer_once_it_is_not_needed() {
    let home = tempfile::tempdir().unwrap();
    let commit = "tree 4b825dc642cb6eb9a060e54bf8d69288fbee4904\nauthor A <a@example.com> 1766480000 +0000\ncommitter A <a@example.com> 1766480000 +0000\n\nFirst\n";
    let object = nod_protocol::b64(commit.as_bytes());
    let request = format!(r#"{{"object":"{object}","facts":{{}},"pc":"PC","limit_secs":30}}"#);
    let (ask, said) = (home.path().join("ask"), home.path().join("said"));
    std::fs::write(&ask, format!("{request}\n")).unwrap();
    let desk = Desk::new("Prompt");
    let line =
        format!("(type \"{}\" & ping -n 9 127.0.0.1 >nul) | \"{NOD}\" prompt > \"{}\"", ask.display(), said.display());
    let prompt = desk.run(home.path(), &line);
    assert!(desk.wait_for_window(), "no prompt appeared");
    assert_eq!(prompt.wait(Duration::from_secs(15)), Some(0));
    assert_eq!(std::fs::read_to_string(&said).unwrap(), "", "it must not answer for the owner");
}
