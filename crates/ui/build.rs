/* =============================================================================================
 * Building the window
 * ---------------------------------------------------------------------------------------------
 * Slint turns the interface into Rust with its fonts, icons and translations inside. On Windows
 * the program also carries its icon and the name that the taskbar and the Task Manager show.
 * =========================================================================================== */

fn main() {
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent-dark".into())
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles)
        .with_bundled_translations("locales")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/app.slint", config).unwrap();

    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("../../docs/brand/icon.ico")
        .set("FileDescription", "Polaris360")
        .set("ProductName", "Polaris360")
        .compile()
        .unwrap();
}
