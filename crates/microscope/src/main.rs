//! `microscope [port]`: start the live demo and print its address.

fn main() {
    let port = match std::env::args().nth(1).map(|a| a.parse()) {
        None => 7432,
        Some(Ok(p)) => p,
        Some(Err(_)) => {
            eprintln!("usage: microscope [port]");
            std::process::exit(2);
        }
    };
    println!("building the controller...");
    match microscope::server::Server::start(port) {
        Ok(s) => {
            println!("OBELISK microscope: http://127.0.0.1:{}/", s.port());
            println!("stop it with Ctrl-C");
            s.serve();
        }
        Err(e) => {
            eprintln!("cannot listen on port {port}: {e}");
            std::process::exit(1);
        }
    }
}
