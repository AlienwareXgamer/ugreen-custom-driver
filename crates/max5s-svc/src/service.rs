use std::path::Path;

pub fn run_service_main(console_mode: bool, journal_path: &Path) -> Result<(), String> {
    if console_mode {
        println!("max5s-svc running in console mode (Named Pipe: \\\\.\\pipe\\Max5sStudioSvc)...");
        return crate::pipe_server::run_pipe_server_once(journal_path);
    }
    #[cfg(windows)]
    {
        crate::pipe_server::run_pipe_server_once(journal_path)
    }
    #[cfg(not(windows))]
    {
        Err("Windows Service mode is only supported on Windows".to_string())
    }
}
