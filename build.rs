fn main () {
    let is_sender = std::env::var("IS_SENDER").is_ok();
    
    if is_sender {
        println!("cargo:warning=SDL2 feature enabled, linking SDL2");
        println!("cargo:rustc-link-search=native=/home/null/Coding/tools/controller/libs");
        println!("cargo:rustc-link-lib=asound");
    }
}