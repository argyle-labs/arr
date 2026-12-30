plugin_toolkit::instrument::bootstrap!();

fn main() -> plugin_toolkit::anyhow::Result<()> {
    arr_base::serve(prowlarr::APP)
}
