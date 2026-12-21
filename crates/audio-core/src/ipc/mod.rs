//! Line-delimited JSON named-pipe IPC protocol and overlapped client/server transport.

mod pipe;
mod protocol;

pub use pipe::{
    install_ctrl_c_daemon_shutdown, send_ipc_request, send_ipc_request_with_timeout,
    serve_named_pipe_concurrent, with_non_inheritable_stdio, DEFAULT_IPC_TIMEOUT,
    DEFAULT_PIPE_NAME,
};
pub use protocol::{
    DaemonStatus, EndpointStatus, IpcRequest, IpcResponse, LoopbackStatus, PeakLevels,
    PresetSummary, SessionStatus,
};
