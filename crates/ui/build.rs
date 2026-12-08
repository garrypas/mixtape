//! Embeds the app icon in the Windows executable. Nothing to do on other platforms: macOS gets
//! its icon from the app bundle (packaging/macos/build-dmg.sh).

fn main() {
    println!("cargo:rerun-if-changed=../../packaging/icon/icon.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../packaging/icon/icon.ico");
        res.compile().expect("embedding the Windows icon");
    }
}
