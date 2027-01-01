//! A web server for one page on this computer. Standard library only.
//!
//! It listens on the loopback address, answers only requests that name that
//! address as their host, and takes commands only with a header that a page
//! from elsewhere cannot send. The page itself is compiled in.

use crate::live::{Event, Live, Trouble, What, TROUBLES};
use crate::machine::{Machine, OUTPUTS};
use crate::trace::Lab;
use firmware::product::{FRAME, SCAN_MS};
use kit::Json;
use rig::works::{PANEL, PANEL_TARGET};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const PAGE: [(&str, &str, &str); 3] = [
    ("/", "text/html; charset=utf-8", include_str!("../../../web/index.html")),
    ("/style.css", "text/css; charset=utf-8", include_str!("../../../web/style.css")),
    ("/app.js", "text/javascript; charset=utf-8", include_str!("../../../web/app.js")),
];

struct Running {
    live: Live,
    paused: bool,
    /// Counts restarts, so that the page can tell runs apart.
    run: u64,
}

struct Shared {
    running: Mutex<Running>,
    lab: Mutex<Lab>,
    /// Requests waiting for the run; it steps aside for them.
    waiting: AtomicU32,
    /// Measured cycles per second.
    speed: AtomicU64,
}

impl Shared {
    fn running(&self) -> MutexGuard<'_, Running> {
        self.waiting.fetch_add(1, Ordering::SeqCst);
        let g = self.running.lock().unwrap();
        self.waiting.fetch_sub(1, Ordering::SeqCst);
        g
    }
}

pub struct Server {
    listener: TcpListener,
    shared: Arc<Shared>,
}

impl Server {
    /// Build the controller, switch it on and listen. Port 0 picks a free one.
    pub fn start(port: u16) -> std::io::Result<Server> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let machine = Arc::new(Machine::new(true));
        let shared = Arc::new(Shared {
            running: Mutex::new(Running { live: Live::new(machine.clone(), 1), paused: false, run: 1 }),
            lab: Mutex::new(Lab::new(machine)),
            waiting: AtomicU32::new(0),
            speed: AtomicU64::new(0),
        });
        let s = shared.clone();
        std::thread::spawn(move || run_forever(&s));
        Ok(Server { listener, shared })
    }

    pub fn port(&self) -> u16 {
        self.listener.local_addr().unwrap().port()
    }

    pub fn serve(self) {
        for c in self.listener.incoming().flatten() {
            let shared = self.shared.clone();
            std::thread::spawn(move || {
                let _ = answer(c, &shared);
            });
        }
    }
}

/// Step the controller in small pieces, letting requests in between.
fn run_forever(s: &Shared) {
    let (mut since, mut done) = (Instant::now(), 0u64);
    loop {
        while s.waiting.load(Ordering::SeqCst) > 0 {
            std::thread::sleep(Duration::from_micros(200));
        }
        let mut idle = false;
        {
            let mut r = s.running.lock().unwrap();
            // A pause takes effect when the frame is complete, so that
            // everything on the screen can be looked into.
            let frame_done = r.live.frames.back().is_none_or(|f| f.end == r.live.works.rig.cycle());
            if r.paused && r.live.booted && frame_done {
                idle = true;
            } else {
                let mut piece = 20_000;
                if let Some(f) = r.live.frames.back().filter(|f| f.end > r.live.works.rig.cycle()) {
                    piece = piece.min(f.end - r.live.works.rig.cycle());
                }
                r.live.run(piece);
                done += piece;
            }
        }
        if idle {
            std::thread::sleep(Duration::from_millis(15));
        }
        if since.elapsed() > Duration::from_millis(500) {
            s.speed.store((done as f64 / since.elapsed().as_secs_f64()) as u64, Ordering::Relaxed);
            (since, done) = (Instant::now(), 0);
        }
    }
}

fn number(v: u64) -> Json {
    Json::from(v)
}

fn cause_name(cause: u32) -> (&'static str, &'static str) {
    match cause {
        1 => ("PMP", "ran an instruction outside its memory"),
        2 => ("decoder", "used an instruction that user mode does not have"),
        5 => ("PMP", "read memory outside its regions"),
        7 => ("PMP", "wrote memory outside its regions"),
        24 => ("memory tag", "ran a word that belongs to somebody else"),
        25 => ("memory tag", "read a word or device that belongs to somebody else"),
        26 => ("memory tag", "wrote a word or device that belongs to somebody else"),
        _ => ("processor", "made an access the processor refuses"),
    }
}

fn event_json(e: &Event) -> Json {
    let mut o = vec![("id", number(e.id)), ("cycle", number(e.cycle)), ("frame", number(e.frame)), ("time", Json::from(e.time))];
    match e.what {
        What::Output { bit, on } => {
            o.extend([("kind", Json::from("output")), ("bit", number(bit as u64)), ("on", Json::from(on)), ("name", Json::from(OUTPUTS[bit as usize].1))]);
        }
        What::Fault { cause, addr, .. } => {
            let (layer, did) = cause_name(cause);
            o.extend([("kind", Json::from("fault")), ("cause", number(cause as u64)), ("layer", Json::from(layer)), ("did", Json::from(did)), ("address", Json::from(format!("{addr:08x}")))]);
        }
        What::Safe => o.push(("kind", Json::from("safe"))),
    }
    Json::obj(o)
}

/// What the page needs to know ten times a second.
fn state(s: &Shared, since: &mut u64, run: &mut u64) -> Json {
    let r = s.running();
    if *run != r.run {
        (*run, *since) = (r.run, 0);
    }
    let l = &r.live;
    let p = &l.works.plant;
    let c = l.works.commands;
    let new: Vec<Json> = l.events.iter().filter(|e| e.id > *since).map(event_json).collect();
    *since = l.events.back().map_or(*since, |e| e.id);
    let oldest = l.frames.front().map_or(0, |f| f.start.rig.sim.cycle);
    let sensors = p.sensors.iter().map(|x| Json::Arr(vec![Json::from(x.name), number(x.microamps().max(0) as u64)])).collect();
    let round = |v: f64| Json::from((v * 1e4).round() / 1e4);
    let trouble = if l.booted { l.kernel_trouble() } else { 0 };
    Json::obj(vec![
        ("run", number(r.run)),
        ("cycle", number(l.works.rig.cycle())),
        ("oldest", number(oldest)),
        ("frame", number(l.frames.back().map_or(0, |f| f.index))),
        ("paused", Json::from(r.paused)),
        ("booted", Json::from(l.booted)),
        ("healthy", Json::from(!l.halted)),
        ("protected", Json::from(l.machine.protected)),
        ("speed", number(s.speed.load(Ordering::Relaxed))),
        ("trouble", Json::from(TROUBLES.iter().find(|t| t.0 == l.trouble).unwrap().1)),
        ("complaint", number(trouble as u64)),
        ("faults", number(if l.booted { l.kernel("faults", 1) as u64 } else { 0 })),
        ("late", number(if l.booted { l.kernel("late", 0) as u64 } else { 0 })),
        ("outputs", number(l.works.rig.outputs() as u64)),
        (
            "bus",
            Json::obj(vec![
                ("asked", number(l.works.rig.bus.stations[PANEL].holding[PANEL_TARGET] as u64)),
                ("target", number(if l.booted { l.task_word(0, "target", 0) as u64 } else { 0 })),
                ("taken", number(if l.booted { l.task_word(2, "refused", 0) as u64 } else { 0 })),
                ("refused", number(if l.booted { (1..8).map(|i| l.task_word(2, "refused", i) as u64).sum() } else { 0 })),
            ]),
        ),
        (
            "plant",
            Json::obj(vec![
                ("time", Json::from((p.time * 10.0).round() / 10.0)),
                ("raw", round(p.raw.level)),
                ("clear", round(p.clear.level)),
                ("chlorine", round(p.clear.concentration())),
                ("v101", round(p.v101)),
                ("in", round(p.q_in * 1000.0)),
                ("transfer", round(p.q_transfer * 1000.0)),
                ("town", round(p.q_town * 1000.0)),
                ("pressure", round(p.pressure)),
                ("demand", round(p.demand)),
                ("spilled", round(p.raw.spilled + p.clear.spilled)),
                ("dry", Json::from(p.dry.round())),
                ("dosing", Json::from(c.p201_run)),
                ("p101", Json::from(c.p101_run)),
                ("p301", Json::from(c.p301_run)),
                ("sensors", Json::Arr(sensors)),
            ]),
        ),
        ("events", Json::Arr(new)),
    ])
}

fn setup(s: &Shared) -> Json {
    Json::obj(vec![
        // The program that runs now: the comparison build has another one.
        ("source", Json::from(s.running().live.machine.source.clone())),
        ("frame", number(FRAME as u64)),
        ("scan_ms", number(SCAN_MS as u64)),
        ("troubles", Json::Arr(TROUBLES.iter().map(|t| Json::Arr(vec![Json::from(t.1), Json::from(t.2)])).collect())),
    ])
}

fn find(s: &Shared, q: &HashMap<String, String>) -> Result<(crate::live::Frame, Event), String> {
    let id: u64 = q.get("id").and_then(|v| v.parse().ok()).ok_or("which event?")?;
    // The frame of a fresh event may still be running. It is over soon.
    for _ in 0..100 {
        let r = s.running();
        let e = r.live.events.iter().find(|e| e.id == id).cloned().ok_or("this event is no longer remembered")?;
        if let Some(f) = r.live.frame_at(e.cycle) {
            return Ok((f.clone(), e));
        }
        if r.live.frames.back().is_none_or(|f| f.index != e.frame) {
            return Err("this event is older than the history that is kept".into());
        }
        drop(r);
        std::thread::sleep(Duration::from_millis(10));
    }
    Err("the frame of this event does not end".into())
}

fn ask(s: &Shared, path: &str, q: &HashMap<String, String>) -> Result<Json, String> {
    let num = |k: &str, or: u64| q.get(k).and_then(|v| v.parse().ok()).unwrap_or(or);
    match path {
        "/api/setup" => Ok(setup(s)),
        "/api/event" => {
            let (f, e) = find(s, q)?;
            s.lab.lock().unwrap().trace(&f, &e)
        }
        "/api/pipeline" => {
            let cycle = num("cycle", 0);
            let f = s.running().live.frame_at(cycle).cloned().ok_or("this cycle is outside the history that is kept")?;
            Ok(s.lab.lock().unwrap().pipeline(&f, cycle, num("before", 6).min(40), num("after", 5).min(40)))
        }
        "/api/gates" => {
            let (f, e) = find(s, q)?;
            let cycle = num("cycle", e.cycle);
            let at = f.start.rig.sim.cycle;
            if !(at..f.end).contains(&cycle) {
                return Err("this cycle is not in the frame of the event".into());
            }
            s.lab.lock().unwrap().gates(&f, cycle, &e.what)
        }
        _ => Err("no such question".into()),
    }
}

fn act(s: &Shared, q: &HashMap<String, String>) -> Result<Json, String> {
    let to = q.get("to").map(String::as_str).unwrap_or("");
    match q.get("what").map(String::as_str).unwrap_or("") {
        "pause" => s.running().paused = true,
        "resume" => s.running().paused = false,
        "reset" => s.running().live.press_reset(),
        "demand" => s.running().live.demand(to.parse().map_err(|_| "demand is a number from 0 to 1")?),
        "panel" => s.running().live.panel(to.parse().map_err(|_| "the target is a whole number")?),
        "cause" => {
            let t = TROUBLES.iter().find(|t| t.1 == to).ok_or("unknown trouble")?.0;
            let mut r = s.running();
            if !r.live.booted && t != Trouble::None {
                return Err("the controller is still starting".into());
            }
            r.live.cause(t);
        }
        "restart" => {
            let machine = Arc::new(Machine::new(to != "baseline"));
            // Always in this order: first the lab, then the run.
            let mut lab = s.lab.lock().unwrap();
            let mut r = s.running();
            *lab = Lab::new(machine.clone());
            let run = r.run + 1;
            *r = Running { live: Live::new(machine, run), paused: false, run };
        }
        _ => return Err("unknown command".into()),
    }
    Ok(Json::obj(vec![("ok", Json::from(true))]))
}

fn send(c: &mut TcpStream, status: &str, kind: &str, body: &[u8]) -> std::io::Result<()> {
    write!(
        c,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; frame-ancestors 'none'\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    c.write_all(body)
}

fn answer(mut c: TcpStream, s: &Shared) -> std::io::Result<()> {
    c.set_read_timeout(Some(Duration::from_secs(5)))?;
    let port = c.local_addr()?.port();
    // A request is a few short lines. Anything longer is not from the page.
    let mut input = BufReader::new(c.try_clone()?.take(16 * 1024));
    let mut first = String::new();
    input.read_line(&mut first)?;
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let mut parts = first.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let host = headers.get("host").map(String::as_str).unwrap_or("");
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
        return send(&mut c, "403 Forbidden", "text/plain", b"wrong host\n");
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let q: HashMap<String, String> = query.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect();
    if method == "GET" {
        if path == "/board.json" {
            return send(&mut c, "200 OK", "application/json", crate::board::LAYOUT.as_bytes());
        }
        if let Some((_, kind, body)) = PAGE.iter().find(|p| p.0 == path) {
            return send(&mut c, "200 OK", kind, body.as_bytes());
        }
        if path == "/favicon.ico" {
            return send(&mut c, "204 No Content", "image/x-icon", b"");
        }
        if path == "/api/live" {
            write!(c, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n")?;
            let (mut since, mut run) = (0, 0);
            loop {
                let j = state(s, &mut since, &mut run).compact();
                write!(c, "data: {j}\n\n")?;
                c.flush()?;
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
    let result = match method {
        "GET" => ask(s, path, &q),
        "POST" if path == "/api/do" && headers.get("x-microscope").is_some_and(|v| v == "1") => act(s, &q),
        _ => Err("not allowed".into()),
    };
    match result {
        Ok(j) => send(&mut c, "200 OK", "application/json", j.compact().as_bytes()),
        // Not a failure of the server: the page shows the reason.
        Err(e) => send(&mut c, "200 OK", "application/json", Json::obj(vec![("error", Json::from(e))]).compact().as_bytes()),
    }
}
