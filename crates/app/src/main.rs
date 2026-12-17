// A windowed program in every build, debug too (as Mister Download Manager): a console program
// gets a terminal window from Windows at every start, and test copies started by tools and
// agents opened hundreds of them on the maintainer's screen. Errors go to the log instead.
#![windows_subsystem = "windows"]

fn main() -> std::process::ExitCode {
    mcl_app::main()
}
