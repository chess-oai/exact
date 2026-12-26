#[cfg(target_os = "linux")]
fn main() -> Result<(), String> {
    exact_linux::desktop::run_queries(exact_linux_api::Provider::TimedQueries)
}
#[cfg(not(target_os = "linux"))]
fn main() -> Result<(), String> {
    Err("Linux required".into())
}
