use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::{FromRawHandle, RawHandle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::core::HSTRING;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_HANDLE_EOF,
    ERROR_IO_PENDING, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE,
    INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FlushFileBuffers, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::Console::{
    SetConsoleCtrlHandler, CTRL_BREAK_EVENT, CTRL_CLOSE_EVENT, CTRL_C_EVENT,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects, WaitForSingleObject, INFINITE,
};

use crate::{DataFlow, DeviceRole};

pub const DEFAULT_PIPE_NAME: &str = r"\\.\pipe\winsounddeck-daemon";
pub const DEFAULT_IPC_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcRequest {
    Ping,
    GetStatus,
    GetPeaks,
    ListPresets,
    ApplyPreset {
        id: String,
    },
    SaveCurrentAsPreset {
        name: String,
    },
    DeletePreset {
        id: String,
    },
    RenamePreset {
        id: String,
        new_name: String,
    },
    ReorderPresets {
        ids: Vec<String>,
    },
    ClearActivePreset,
    SetEndpointVolume {
        flow: DataFlow,
        endpoint_id: String,
        volume: f32,
    },
    SetEndpointMute {
        flow: DataFlow,
        endpoint_id: String,
        muted: bool,
    },
    SetSessionMute {
        endpoint_id: String,
        pid: u32,
        #[serde(default)]
        app_key: Option<String>,
        muted: bool,
    },
    RouteApp {
        pid: u32,
        #[serde(default)]
        app_key: Option<String>,
        flow: DataFlow,
        endpoint_id: String,
    },
    StartLoopback {
        pid: u32,
        #[serde(default)]
        app_key: Option<String>,
        target_endpoint_id: String,
        volume: f32,
    },
    StopLoopback {
        pid: u32,
        #[serde(default)]
        app_key: Option<String>,
        target_endpoint_id: String,
    },
    SetAppOutputVolume {
        pid: u32,
        #[serde(default)]
        app_key: Option<String>,
        endpoint_id: String,
        volume: f32,
        finalize: bool,
    },
    SetAppPinned {
        pid: u32,
        #[serde(default)]
        app_key: Option<String>,
        pinned: bool,
    },
    ClearUnpinnedApps,
    SetEndpointAllowed {
        endpoint_id: String,
        allowed: bool,
    },
    ForgetEndpoint {
        endpoint_id: String,
    },
    SetDefaultEndpoint {
        endpoint_id: String,
        role: DeviceRole,
    },
    SetIncludeDisconnected {
        include: bool,
    },
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EndpointStatus {
    pub id: String,
    pub friendly_name: String,
    pub flow: DataFlow,
    pub volume: f32,
    pub muted: bool,
    pub is_default_multimedia: bool,
    pub is_default_communications: bool,
    #[serde(default = "default_true")]
    pub is_allowed: bool,
    #[serde(default = "default_true")]
    pub is_connected: bool,
    #[serde(default)]
    pub is_bluetooth: bool,
    #[serde(default)]
    pub last_seen: Option<u64>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionStatus {
    pub endpoint_id: String,
    pub pid: u32,
    #[serde(default)]
    pub app_key: String,
    pub exe_name: String,
    pub root_exe_name: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub is_active: bool,
    #[serde(default)]
    pub is_pinned: bool,
    pub volume: f32,
    pub muted: bool,
    #[serde(default)]
    pub saved_volumes: HashMap<String, f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoopbackStatus {
    pub pid: u32,
    #[serde(default)]
    pub app_key: String,
    pub target_endpoint_id: String,
    pub volume: f32,
    pub muted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub active_preset_id: Option<String>,
    pub endpoints: Vec<EndpointStatus>,
    pub sessions: Vec<SessionStatus>,
    #[serde(default)]
    pub loopbacks: Vec<LoopbackStatus>,
    #[serde(default)]
    pub include_disconnected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresetSummary {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PeakLevels {
    pub endpoints: HashMap<String, f32>,
    pub sessions: HashMap<String, f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcResponse {
    Pong,
    Status(DaemonStatus),
    Peaks(PeakLevels),
    Presets {
        active_preset_id: Option<String>,
        presets: Vec<PresetSummary>,
    },
    Ok,
    Error {
        message: String,
    },
}

/// Registers a Windows console control handler (`Ctrl+C`, `Ctrl+Break`, console close)
/// that sends `IpcRequest::Shutdown` to `DEFAULT_PIPE_NAME` before exiting the process.
pub fn install_ctrl_c_daemon_shutdown() {
    unsafe extern "system" fn handler(ctrl_type: u32) -> windows::Win32::Foundation::BOOL {
        if matches!(ctrl_type, CTRL_C_EVENT | CTRL_BREAK_EVENT | CTRL_CLOSE_EVENT) {
            let _ = send_ipc_request(DEFAULT_PIPE_NAME, &IpcRequest::Shutdown);
            std::process::exit(0);
        }
        false.into()
    }
    let _ = unsafe { SetConsoleCtrlHandler(Some(handler), true) };
}

/// Sends a single line-delimited JSON request over a Windows Named Pipe and awaits the response
/// up to `DEFAULT_IPC_TIMEOUT`.
pub fn send_ipc_request(pipe_name: &str, req: &IpcRequest) -> std::io::Result<IpcResponse> {
    send_ipc_request_with_timeout(pipe_name, req, DEFAULT_IPC_TIMEOUT)
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` is a valid, owned Win32 handle not yet closed.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Sends a single line-delimited JSON request over a Windows Named Pipe with an explicit timeout.
pub fn send_ipc_request_with_timeout(
    pipe_name: &str,
    req: &IpcRequest,
    timeout: Duration,
) -> std::io::Result<IpcResponse> {
    let deadline = Instant::now() + timeout;
    let pipe = open_pipe_with_retry(pipe_name, deadline)?;
    // SAFETY: Creating a manual-reset, initially non-signaled Win32 event.
    let event_raw = unsafe { CreateEventW(None, true, false, None) }
        .map_err(|e| std::io::Error::from_raw_os_error(e.code().0))?;
    let event = OwnedHandle(event_raw);

    let mut line = serde_json::to_string(req)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    line.push('\n');

    write_all_overlapped(pipe.0, event.0, line.as_bytes(), deadline)?;
    let resp_line = read_line_overlapped(pipe.0, event.0, deadline)?;

    serde_json::from_str(&resp_line)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

fn open_pipe_with_retry(pipe_name: &str, deadline: Instant) -> std::io::Result<OwnedHandle> {
    const MAX_NOT_FOUND_ATTEMPTS: usize = 20;
    let wide_name = HSTRING::from(pipe_name);
    let mut not_found_attempts = 0usize;
    loop {
        // SAFETY: `wide_name` is a valid null-terminated UTF-16 string.
        let res = unsafe {
            CreateFileW(
                &wide_name,
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                None,
            )
        };
        match res {
            Ok(handle) => return Ok(OwnedHandle(handle)),
            Err(e) if e.code() == ERROR_PIPE_BUSY.to_hresult() && Instant::now() < deadline => {
                let sleep_for = Duration::from_millis(5)
                    .min(deadline.saturating_duration_since(Instant::now()));
                if sleep_for.is_zero() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "Timed out waiting for busy named pipe",
                    ));
                }
                std::thread::sleep(sleep_for);
            }
            Err(e)
                if e.code() == ERROR_FILE_NOT_FOUND.to_hresult()
                    && not_found_attempts + 1 < MAX_NOT_FOUND_ATTEMPTS
                    && Instant::now() < deadline =>
            {
                not_found_attempts += 1;
                let sleep_for = Duration::from_millis(5)
                    .min(deadline.saturating_duration_since(Instant::now()));
                if !sleep_for.is_zero() {
                    std::thread::sleep(sleep_for);
                }
            }
            Err(e) => return Err(std::io::Error::from_raw_os_error(e.code().0)),
        }
    }
}

fn wait_overlapped(
    pipe: HANDLE,
    event: HANDLE,
    overlapped: &OVERLAPPED,
    deadline: Instant,
) -> std::io::Result<u32> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        // SAFETY: `pipe` and `overlapped` are valid for the pending I/O operation.
        unsafe {
            let _ = CancelIoEx(pipe, Some(overlapped));
            let mut dummy = 0u32;
            let _ = GetOverlappedResult(pipe, overlapped, &mut dummy, true);
        }
        return Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "IPC operation timed out",
        ));
    }
    let timeout_ms = remaining.as_millis().min(u32::MAX as u128) as u32;
    // SAFETY: `event` is a valid Win32 event handle.
    let wait = unsafe { WaitForSingleObject(event, timeout_ms) };
    if wait == WAIT_OBJECT_0 {
        let mut transferred = 0u32;
        // SAFETY: I/O completed; `overlapped` remains valid until `GetOverlappedResult` returns.
        unsafe { GetOverlappedResult(pipe, overlapped, &mut transferred, false) }
            .map_err(|e| std::io::Error::from_raw_os_error(e.code().0))?;
        return Ok(transferred);
    }
    // SAFETY: Cancel pending I/O before `overlapped` goes out of scope.
    unsafe {
        let _ = CancelIoEx(pipe, Some(overlapped));
        let mut dummy = 0u32;
        let _ = GetOverlappedResult(pipe, overlapped, &mut dummy, true);
    }
    if wait == WAIT_TIMEOUT {
        Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "IPC operation timed out",
        ))
    } else {
        Err(std::io::Error::last_os_error())
    }
}

fn write_all_overlapped(
    pipe: HANDLE,
    event: HANDLE,
    mut data: &[u8],
    deadline: Instant,
) -> std::io::Result<()> {
    while !data.is_empty() {
        // SAFETY: `event` is a valid manual-reset event handle.
        unsafe { ResetEvent(event) }
            .map_err(|e| std::io::Error::from_raw_os_error(e.code().0))?;
        let mut overlapped = OVERLAPPED {
            hEvent: event,
            ..Default::default()
        };
        let mut written = 0u32;
        // SAFETY: `pipe` is an overlapped handle and `overlapped` outlives the I/O call.
        let res = unsafe { WriteFile(pipe, Some(data), Some(&mut written), Some(&mut overlapped)) };
        let n = match res {
            Ok(()) => {
                let mut transferred = 0u32;
                // SAFETY: `WriteFile` completed synchronously; fetch transferred count.
                unsafe { GetOverlappedResult(pipe, &overlapped, &mut transferred, false) }
                    .map_err(|e| std::io::Error::from_raw_os_error(e.code().0))?;
                transferred as usize
            }
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                wait_overlapped(pipe, event, &overlapped, deadline)? as usize
            }
            Err(e) => return Err(std::io::Error::from_raw_os_error(e.code().0)),
        };
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "Failed to write IPC request",
            ));
        }
        data = &data[n..];
    }
    Ok(())
}

fn read_line_overlapped(
    pipe: HANDLE,
    event: HANDLE,
    deadline: Instant,
) -> std::io::Result<String> {
    let mut bytes = Vec::with_capacity(256);
    let mut chunk = [0u8; 4096];
    loop {
        // SAFETY: `event` is a valid manual-reset event handle.
        unsafe { ResetEvent(event) }
            .map_err(|e| std::io::Error::from_raw_os_error(e.code().0))?;
        let mut overlapped = OVERLAPPED {
            hEvent: event,
            ..Default::default()
        };
        let mut read_count = 0u32;
        // SAFETY: `pipe` is an overlapped handle and `chunk` + `overlapped` outlive the I/O call.
        let res = unsafe {
            ReadFile(
                pipe,
                Some(&mut chunk),
                Some(&mut read_count),
                Some(&mut overlapped),
            )
        };
        let n = match res {
            Ok(()) => {
                let mut transferred = 0u32;
                // SAFETY: `ReadFile` completed synchronously; fetch transferred count.
                unsafe { GetOverlappedResult(pipe, &overlapped, &mut transferred, false) }
                    .map_err(|e| std::io::Error::from_raw_os_error(e.code().0))?;
                transferred as usize
            }
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                match wait_overlapped(pipe, event, &overlapped, deadline) {
                    Ok(n) => n as usize,
                    Err(io_err)
                        if io_err.raw_os_error() == Some(ERROR_BROKEN_PIPE.0 as i32)
                            || io_err.raw_os_error() == Some(ERROR_HANDLE_EOF.0 as i32) =>
                    {
                        0
                    }
                    Err(io_err) => return Err(io_err),
                }
            }
            Err(e)
                if e.code() == ERROR_BROKEN_PIPE.to_hresult()
                    || e.code() == ERROR_HANDLE_EOF.to_hresult() =>
            {
                0
            }
            Err(e) => return Err(std::io::Error::from_raw_os_error(e.code().0)),
        };
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..n]);
        if bytes.contains(&b'\n') {
            break;
        }
    }
    String::from_utf8(bytes)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

fn handle_pipe_connection<F>(handle: HANDLE, mut handler: F) -> bool
where
    F: FnMut(IpcRequest) -> (IpcResponse, bool),
{
    // SAFETY: `handle` is an open, connected Named Pipe handle owned by this call.
    let mut file = unsafe { File::from_raw_handle(handle.0 as RawHandle) };
    let mut reader = BufReader::new(&file);
    let mut line = String::new();
    let should_exit = match reader.read_line(&mut line) {
        Ok(0) => false,
        Ok(_) => {
            let (resp, exit) = match serde_json::from_str::<IpcRequest>(&line) {
                Ok(req) => handler(req),
                Err(e) => (
                    IpcResponse::Error {
                        message: format!("Invalid request JSON: {e}"),
                    },
                    false,
                ),
            };
            if let Ok(mut out) = serde_json::to_string(&resp) {
                out.push('\n');
                let _ = file.write_all(out.as_bytes());
                let _ = file.flush();
            }
            exit
        }
        Err(_) => false,
    };

    unsafe {
        let _ = FlushFileBuffers(handle);
        let _ = DisconnectNamedPipe(handle);
    }
    drop(file);
    should_exit
}

fn create_and_accept_pipe(wide_name: &HSTRING) -> std::io::Result<HANDLE> {
    let handle = unsafe {
        CreateNamedPipeW(
            wide_name,
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            PIPE_UNLIMITED_INSTANCES,
            65536,
            65536,
            0,
            None,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error());
    }

    let connected = unsafe { ConnectNamedPipe(handle, None) };
    if let Err(err) = connected {
        let last = unsafe { GetLastError() };
        if last != ERROR_PIPE_CONNECTED {
            let _ = unsafe { File::from_raw_handle(handle.0 as RawHandle) };
            return Err(std::io::Error::from_raw_os_error(err.code().0));
        }
    }
    Ok(handle)
}

/// Blocking Windows Named Pipe server that processes one line-delimited JSON request per connection.
pub fn serve_named_pipe<F>(pipe_name: &str, mut handler: F) -> std::io::Result<()>
where
    F: FnMut(IpcRequest) -> (IpcResponse, bool),
{
    let wide_name = HSTRING::from(pipe_name);
    loop {
        let handle = create_and_accept_pipe(&wide_name)?;
        if handle_pipe_connection(handle, &mut handler) {
            break;
        }
    }
    Ok(())
}

fn handle_pipe_connection_overlapped<F>(
    pipe: OwnedHandle,
    event: HANDLE,
    mut handler: F,
) -> bool
where
    F: FnMut(IpcRequest) -> (IpcResponse, bool),
{
    let deadline = Instant::now() + Duration::from_secs(30);
    let should_exit = match read_line_overlapped(pipe.0, event, deadline) {
        Ok(line) if line.is_empty() => false,
        Ok(line) => {
            let (resp, exit) = match serde_json::from_str::<IpcRequest>(&line) {
                Ok(req) => handler(req),
                Err(e) => (
                    IpcResponse::Error {
                        message: format!("Invalid request JSON: {e}"),
                    },
                    false,
                ),
            };
            if let Ok(mut out) = serde_json::to_string(&resp) {
                out.push('\n');
                let _ = write_all_overlapped(pipe.0, event, out.as_bytes(), deadline);
            }
            exit
        }
        Err(_) => false,
    };

    unsafe {
        let _ = FlushFileBuffers(pipe.0);
        let _ = DisconnectNamedPipe(pipe.0);
    }
    drop(pipe);
    should_exit
}

enum AcceptResult {
    Connected(OwnedHandle),
    Shutdown,
}

fn create_and_accept_pipe_overlapped(
    wide_name: &HSTRING,
    connect_event: HANDLE,
    shutdown_event: HANDLE,
) -> std::io::Result<AcceptResult> {
    let raw = unsafe {
        CreateNamedPipeW(
            wide_name,
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            PIPE_UNLIMITED_INSTANCES,
            65536,
            65536,
            0,
            None,
        )
    };
    if raw == INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error());
    }
    let pipe = OwnedHandle(raw);

    unsafe { ResetEvent(connect_event) }
        .map_err(|e| std::io::Error::from_raw_os_error(e.code().0))?;
    let mut overlapped = OVERLAPPED {
        hEvent: connect_event,
        ..Default::default()
    };
    let res = unsafe { ConnectNamedPipe(pipe.0, Some(&mut overlapped)) };
    match res {
        Ok(()) => Ok(AcceptResult::Connected(pipe)),
        Err(err) if err.code() == ERROR_PIPE_CONNECTED.to_hresult() => {
            Ok(AcceptResult::Connected(pipe))
        }
        Err(err) if err.code() == ERROR_IO_PENDING.to_hresult() => {
            let events = [connect_event, shutdown_event];
            let wait = unsafe { WaitForMultipleObjects(&events, false, INFINITE) };
            if wait == WAIT_OBJECT_0 {
                let mut dummy = 0u32;
                unsafe { GetOverlappedResult(pipe.0, &overlapped, &mut dummy, false) }
                    .map_err(|e| std::io::Error::from_raw_os_error(e.code().0))?;
                Ok(AcceptResult::Connected(pipe))
            } else {
                unsafe {
                    let _ = CancelIoEx(pipe.0, Some(&overlapped));
                    let mut dummy = 0u32;
                    let _ = GetOverlappedResult(pipe.0, &overlapped, &mut dummy, true);
                }
                Ok(AcceptResult::Shutdown)
            }
        }
        Err(err) => Err(std::io::Error::from_raw_os_error(err.code().0)),
    }
}

/// Concurrent Windows Named Pipe server backed by a fixed worker pool.
///
/// Each worker thread calls `init_worker()` once at startup (e.g. to initialize COM and
/// `AudioEnumerator` on its thread) and handles connections concurrently so slow requests
/// do not stall lightweight polling like `GetPeaks` or `GetStatus`.
pub fn serve_named_pipe_concurrent<W, Init, F>(
    pipe_name: &str,
    workers: usize,
    init_worker: Init,
    handler: F,
) -> std::io::Result<()>
where
    Init: Fn() -> std::io::Result<W> + Send + Sync + 'static,
    F: Fn(&W, IpcRequest) -> (IpcResponse, bool) + Send + Sync + 'static,
    W: 'static,
{
    let worker_count = workers.max(1);
    let queue = Arc::new((Mutex::new(VecDeque::<usize>::new()), Condvar::new()));
    let shutdown = Arc::new(AtomicBool::new(false));
    let init_worker = Arc::new(init_worker);
    let handler = Arc::new(handler);

    let connect_event = OwnedHandle(
        unsafe { CreateEventW(None, true, false, None) }
            .map_err(|e| std::io::Error::from_raw_os_error(e.code().0))?,
    );
    let shutdown_event = OwnedHandle(
        unsafe { CreateEventW(None, true, false, None) }
            .map_err(|e| std::io::Error::from_raw_os_error(e.code().0))?,
    );
    let shutdown_ev_raw = shutdown_event.0 .0 as usize;

    let mut handles = Vec::with_capacity(worker_count);
    for _ in 0..worker_count {
        let queue_w = Arc::clone(&queue);
        let shutdown_w = Arc::clone(&shutdown);
        let init_w = Arc::clone(&init_worker);
        let handler_w = Arc::clone(&handler);
        handles.push(std::thread::spawn(move || -> std::io::Result<()> {
            let ctx = init_w()?;
            let io_event = OwnedHandle(
                unsafe { CreateEventW(None, true, false, None) }
                    .map_err(|e| std::io::Error::from_raw_os_error(e.code().0))?,
            );
            let (lock, cvar) = &*queue_w;
            loop {
                let raw_handle = {
                    let mut q = lock.lock().expect("pipe queue lock");
                    while q.is_empty() && !shutdown_w.load(Ordering::Acquire) {
                        q = cvar.wait(q).expect("pipe queue cvar");
                    }
                    if let Some(h) = q.pop_front() {
                        h
                    } else if shutdown_w.load(Ordering::Acquire) {
                        break;
                    } else {
                        continue;
                    }
                };
                let pipe = OwnedHandle(HANDLE(raw_handle as *mut std::ffi::c_void));
                let should_exit =
                    handle_pipe_connection_overlapped(pipe, io_event.0, |req| handler_w(&ctx, req));
                if should_exit {
                    shutdown_w.store(true, Ordering::Release);
                    cvar.notify_all();
                    // SAFETY: `shutdown_event` remains alive on the accept thread until all workers join.
                    unsafe {
                        let _ = SetEvent(HANDLE(shutdown_ev_raw as *mut std::ffi::c_void));
                    }
                    break;
                }
            }
            Ok(())
        }));
    }

    let wide_name = HSTRING::from(pipe_name);
    let mut accept_err = None;
    loop {
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        match create_and_accept_pipe_overlapped(&wide_name, connect_event.0, shutdown_event.0) {
            Ok(AcceptResult::Connected(pipe)) => {
                if shutdown.load(Ordering::Acquire) {
                    unsafe {
                        let _ = DisconnectNamedPipe(pipe.0);
                    }
                    drop(pipe);
                    break;
                }
                let raw = pipe.0 .0 as usize;
                std::mem::forget(pipe);
                let (lock, cvar) = &*queue;
                lock.lock().expect("pipe queue lock").push_back(raw);
                cvar.notify_one();
            }
            Ok(AcceptResult::Shutdown) => break,
            Err(e) => {
                accept_err = Some(e);
                break;
            }
        }
    }

    shutdown.store(true, Ordering::Release);
    unsafe {
        let _ = SetEvent(shutdown_event.0);
    }
    queue.1.notify_all();
    for h in handles {
        let _ = h.join();
    }

    match accept_err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_request_round_trips_with_optional_app_key() {
        let legacy_json = r#"{"type":"set_app_output_volume","pid":42,"endpoint_id":"ep1","volume":0.75,"finalize":true}"#;
        let parsed: IpcRequest = serde_json::from_str(legacy_json).expect("deserialize legacy");
        match parsed {
            IpcRequest::SetAppOutputVolume {
                pid,
                app_key,
                endpoint_id,
                volume,
                finalize,
            } => {
                assert_eq!(pid, 42);
                assert_eq!(app_key, None);
                assert_eq!(endpoint_id, "ep1");
                assert!((volume - 0.75).abs() < f32::EPSILON);
                assert!(finalize);
            }
            other => panic!("unexpected variant: {other:?}"),
        }

        let pinned_req = IpcRequest::SetAppPinned {
            pid: 0,
            app_key: Some("c:\\app.exe".to_string()),
            pinned: true,
        };
        let encoded = serde_json::to_string(&pinned_req).expect("serialize");
        let decoded: IpcRequest = serde_json::from_str(&encoded).expect("deserialize");
        assert!(matches!(
            decoded,
            IpcRequest::SetAppPinned {
                pid: 0,
                app_key: Some(_),
                pinned: true
            }
        ));
    }

    #[test]
    fn peak_levels_response_round_trips() {
        let mut peaks = PeakLevels::default();
        peaks.endpoints.insert("ep-render".to_string(), 0.42);
        peaks.sessions.insert("8484".to_string(), 0.28);

        let resp = IpcResponse::Peaks(peaks);
        let json = serde_json::to_string(&resp).expect("serialize");
        let decoded: IpcResponse = serde_json::from_str(&json).expect("deserialize");
        match decoded {
            IpcResponse::Peaks(p) => {
                assert!((p.endpoints["ep-render"] - 0.42).abs() < 1e-6);
                assert!((p.sessions["8484"] - 0.28).abs() < 1e-6);
            }
            other => panic!("unexpected response: {other:?}"),
        }
    }

    #[test]
    fn send_ipc_request_with_timeout_returns_timed_out_when_server_stalls() {
        let pipe_name = format!(
            r"\\.\pipe\winsounddeck-test-timeout-{}",
            std::process::id()
        );
        let wide_name = HSTRING::from(pipe_name.as_str());
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel();

        let server = std::thread::spawn(move || {
            let handle = unsafe {
                CreateNamedPipeW(
                    &wide_name,
                    PIPE_ACCESS_DUPLEX,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                    1,
                    4096,
                    4096,
                    0,
                    None,
                )
            };
            assert_ne!(handle, INVALID_HANDLE_VALUE);
            let _ = ready_tx.send(());
            let _ = unsafe { ConnectNamedPipe(handle, None) };
            let file = unsafe { File::from_raw_handle(handle.0 as RawHandle) };
            let mut reader = BufReader::new(&file);
            let mut req_line = String::new();
            let _ = reader.read_line(&mut req_line);
            // Hold the pipe open without writing a response until the client times out.
            let _ = done_rx.recv_timeout(Duration::from_secs(5));
            unsafe {
                let _ = DisconnectNamedPipe(handle);
            }
            drop(file);
        });

        ready_rx.recv().expect("server ready");
        let start = std::time::Instant::now();
        let err = send_ipc_request_with_timeout(
            &pipe_name,
            &IpcRequest::Ping,
            Duration::from_millis(150),
        )
        .expect_err("stalled server must time out");
        let elapsed = start.elapsed();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert!(elapsed < Duration::from_secs(2), "elapsed: {elapsed:?}");
        let _ = done_tx.send(());
        server.join().expect("server join");
    }

    #[test]
    fn send_ipc_request_with_timeout_succeeds_on_responsive_server() {
        let pipe_name = format!(
            r"\\.\pipe\winsounddeck-test-ok-{}",
            std::process::id()
        );
        let server_pipe = pipe_name.clone();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();

        let server = std::thread::spawn(move || {
            let _ = ready_tx.send(());
            serve_named_pipe(&server_pipe, |req| match req {
                IpcRequest::Ping => (IpcResponse::Pong, true),
                other => (
                    IpcResponse::Error {
                        message: format!("unexpected: {other:?}"),
                    },
                    true,
                ),
            })
            .expect("serve_named_pipe");
        });

        ready_rx.recv().expect("server ready");
        let resp = send_ipc_request_with_timeout(
            &pipe_name,
            &IpcRequest::Ping,
            Duration::from_secs(2),
        )
        .expect("ping should succeed");
        server.join().expect("server join");

        assert!(matches!(resp, IpcResponse::Pong));
    }

    #[test]
    fn send_ipc_request_with_timeout_retries_pipe_busy_past_100ms() {
        let pipe_name = format!(
            r"\\.\pipe\winsounddeck-test-busy-{}",
            std::process::id()
        );
        let server_pipe = pipe_name.clone();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();

        let server = std::thread::spawn(move || {
            let _ = ready_tx.send(());
            let mut count = 0usize;
            serve_named_pipe(&server_pipe, |req| {
                count += 1;
                if count == 1 {
                    std::thread::sleep(Duration::from_millis(200));
                }
                match req {
                    IpcRequest::Ping => (IpcResponse::Pong, count >= 2),
                    other => (
                        IpcResponse::Error {
                            message: format!("unexpected: {other:?}"),
                        },
                        true,
                    ),
                }
            })
            .expect("serve_named_pipe");
        });

        ready_rx.recv().expect("server ready");
        let pipe_c1 = pipe_name.clone();
        let c1 = std::thread::spawn(move || {
            send_ipc_request_with_timeout(&pipe_c1, &IpcRequest::Ping, Duration::from_secs(2))
        });
        std::thread::sleep(Duration::from_millis(30));
        let r2 = send_ipc_request_with_timeout(
            &pipe_name,
            &IpcRequest::Ping,
            Duration::from_secs(2),
        )
        .expect("second client should wait out pipe busy and succeed");
        let r1 = c1.join().expect("c1 join").expect("first client succeeds");
        server.join().expect("server join");

        assert!(matches!(r1, IpcResponse::Pong));
        assert!(matches!(r2, IpcResponse::Pong));
    }

    #[test]
    fn serve_named_pipe_concurrent_does_not_block_fast_requests_behind_slow_request() {
        let pipe_name = format!(
            r"\\.\pipe\winsounddeck-test-concurrent-{}",
            std::process::id()
        );
        let server_pipe = pipe_name.clone();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let (slow_started_tx, slow_started_rx) = std::sync::mpsc::channel();

        let server = std::thread::spawn(move || {
            let _ = ready_tx.send(());
            serve_named_pipe_concurrent(
                &server_pipe,
                2,
                || Ok(()),
                move |_, req| match req {
                    IpcRequest::GetStatus => {
                        let _ = slow_started_tx.send(());
                        std::thread::sleep(Duration::from_millis(250));
                        (IpcResponse::Ok, false)
                    }
                    IpcRequest::Ping => (IpcResponse::Pong, false),
                    IpcRequest::Shutdown => (IpcResponse::Ok, true),
                    other => (
                        IpcResponse::Error {
                            message: format!("unexpected: {other:?}"),
                        },
                        false,
                    ),
                },
            )
            .expect("serve_named_pipe_concurrent");
        });

        ready_rx.recv().expect("server ready");
        let pipe_slow = pipe_name.clone();
        let slow_client = std::thread::spawn(move || {
            send_ipc_request_with_timeout(
                &pipe_slow,
                &IpcRequest::GetStatus,
                Duration::from_secs(2),
            )
        });

        slow_started_rx.recv().expect("slow request started");
        let fast_start = Instant::now();
        let fast_resp = send_ipc_request_with_timeout(
            &pipe_name,
            &IpcRequest::Ping,
            Duration::from_secs(2),
        )
        .expect("fast ping should succeed while slow request is running");
        let fast_elapsed = fast_start.elapsed();
        assert!(matches!(fast_resp, IpcResponse::Pong));
        assert!(
            fast_elapsed < Duration::from_millis(150),
            "fast request was blocked by slow request: {fast_elapsed:?}"
        );

        let slow_resp = slow_client.join().expect("slow client join").expect("slow ok");
        assert!(matches!(slow_resp, IpcResponse::Ok));

        let shutdown_resp = send_ipc_request_with_timeout(
            &pipe_name,
            &IpcRequest::Shutdown,
            Duration::from_secs(2),
        )
        .expect("shutdown ok");
        assert!(matches!(shutdown_resp, IpcResponse::Ok));
        server.join().expect("server join");
    }
}
