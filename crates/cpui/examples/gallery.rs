//! Widget gallery in one window.

#[path = "common/gallery.rs"]
mod gallery;

#[cpui::hmr(snapshot = serde)]
fn main() -> Result<(), cpui::Error> {
    cpui::run(gallery::options(), gallery::Gallery::new())
}
