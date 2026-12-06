//! Puts the app's icon, `resources/imangoe.ico`, and the name Windows shows for the app into the
//! executable, as Windows resources compiled with the Windows SDK's `rc.exe`. `just icon` draws
//! the ICO from `resources/imangoe.svg`.

fn main() {
    println!("cargo::rerun-if-changed=resources/imangoe.ico");
    // A build script runs on the machine that builds: what counts is what it builds for.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resources = winresource::WindowsResource::new();
    // Icon resource 1, which GPUI loads for its windows: the title bar, the taskbar and Alt+Tab
    // show it, and Explorer shows the executable's first icon, which it is too.
    resources.set_icon("resources/imangoe.ico");
    // Windows names an app by its file description, as Task Manager does, rather than by the
    // package's description.
    resources.set("FileDescription", env!("CARGO_PKG_NAME"));
    if let Err(error) = resources.compile() {
        panic!("unable to put the icon into the executable: {error}");
    }
}
