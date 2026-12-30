fn main() {
    println!("cargo:rerun-if-changed=assets/nod.ico");
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon("assets/nod.ico");
    resource.compile().expect("embedding the application icon failed");
}
