// Brings a window forward the way the bar does. Copied into crates/platform/examples for each version.
fn main() {
    let h: isize = std::env::args().nth(1).unwrap().parse().unwrap();
    sheen_platform::wins::activate(h);
    std::thread::sleep(std::time::Duration::from_millis(500));
}
