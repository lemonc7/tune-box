fn main() {
    topcoat::tailwind::BuildConfig::new()
        .input("assets/tailwind.css")
        .render()
        .expect("Topcoat Tailwind 构建失败");
}
