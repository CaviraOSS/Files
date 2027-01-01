#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(target_os = "linux")]
    unsafe {
        if std::env::var_os("JSC_useFTLJIT").is_none() {
            std::env::set_var("JSC_useFTLJIT", "0");
        }
        if std::env::var_os("JSC_useOMGJIT").is_none() {
            std::env::set_var("JSC_useOMGJIT", "0");
        }
        if std::env::var_os("WEBKIT_DISABLE_MEMORY_ATTRIBUTION").is_none() {
            std::env::set_var("WEBKIT_DISABLE_MEMORY_ATTRIBUTION", "1");
        }
        if std::env::var_os("MALLOC_ARENA_MAX").is_none() {
            std::env::set_var("MALLOC_ARENA_MAX", "2");
        }
        std::env::set_var("GTK_OVERLAY_SCROLLING", "1");
        if std::env::var_os("WEBKIT_GST_DMABUF_SINK_DISABLED").is_none() {
            std::env::set_var("WEBKIT_GST_DMABUF_SINK_DISABLED", "1");
        }
        if std::env::var_os("GST_PLUGIN_FEATURE_RANK").is_none() {
            std::env::set_var(
                "GST_PLUGIN_FEATURE_RANK",
                "vulkanav1dec:NONE,vulkanh264dec:NONE,vulkanh265dec:NONE,vah264dec:NONE,vah265dec:NONE,vavp9dec:NONE,vaav1dec:NONE,vaapidecodebin:NONE,vaapih264dec:NONE,vaapih265dec:NONE",
            );
        }
    }
    files_app_lib::run();
}
