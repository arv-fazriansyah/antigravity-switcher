fn main() {
    println!("cargo:rerun-if-changed=assets/users.png");

    #[cfg(windows)]
    {
        use image::imageops::FilterType;
        use std::path::PathBuf;

        let png_path = PathBuf::from("assets/users.png");
        if png_path.exists() {
            let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR not set"));
            let ico_path = out_dir.join("app.ico");

            if let Ok(img) = image::open(&png_path) {
                let resized = img.resize_exact(256, 256, FilterType::Lanczos3);
                if resized
                    .save_with_format(&ico_path, image::ImageFormat::Ico)
                    .is_ok()
                {
                    let mut res = winresource::WindowsResource::new();
                    res.set_icon(ico_path.to_str().unwrap());
                    let _ = res.compile();
                }
            }
        }
    }
}
