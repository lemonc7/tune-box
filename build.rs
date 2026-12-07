fn main() {
    topcoat::tailwind::BuildConfig::new()
        .input("assets/tailwind.css")
        .render()
        .expect("Topcoat Tailwind 构建失败");

    topcoat::icon::iconify::BuildConfig::new()
        .icon_set_version("lucide", "1.2.153")
        .stage()
        .expect("Lucide 图标集准备失败");
}
