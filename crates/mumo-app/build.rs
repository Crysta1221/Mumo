fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // gpui-pre already embeds the executable manifest (Common Controls v6, Windows 10+
        // supportedOS, PerMonitorV2 DPI), and CVTRES rejects a second one, so app.rc only
        // carries the icon.
        let resource = "../../assets/windows/app.rc";
        println!("cargo:rerun-if-changed={resource}");
        println!("cargo:rerun-if-changed=../../assets/icons/icon.ico");
        embed_resource::compile_for(resource, ["mumo"], embed_resource::NONE)
            .manifest_optional()
            .expect("embed Mumo's Windows icon");
    }
}
