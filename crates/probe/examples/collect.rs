//! The same gathering from a command line: collect OUT.zip   (needs a root shell to see everything)
fn main() -> anyhow::Result<()> {
    let out = std::env::args().nth(1).unwrap_or("probe.zip".into());
    let mut sh = probe::shell::Shell::open(&std::env::current_dir()?)?;
    let mut r = probe::scan::Report::new(std::fs::File::create(&out)?);
    let t = std::time::Instant::now();
    let c = probe::scan::run(&mut sh, &mut r, None, None, &mut |s, c| println!("{:6.1}s {s:?} files {} libs {} jars {} configs {}", t.elapsed().as_secs_f32(), c.files, c.libs, c.jars, c.configs))?;
    r.finish()?;
    println!("{c:#?}");
    Ok(())
}
