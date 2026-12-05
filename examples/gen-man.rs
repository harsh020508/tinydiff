//! Release helper: write the `tinydiff(1)` man page to stdout.

fn main() -> std::io::Result<()> {
    let man = clap_mangen::Man::new(tinydiff::cli::Cli::command());
    man.render(&mut std::io::stdout())
}
