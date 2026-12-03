fn main() {
    // macOS: the interpreter's symbols are resolved when the module is loaded.
    pyo3_build_config::add_extension_module_link_args();
}
