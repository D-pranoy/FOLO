//! `folo controllers`, `folo ask` and `folo identity` (ADR-0058): picking a
//! controller and asking it to let this source in, through the running node's
//! loopback API. The controller is proved by a person who compares the 6-digit
//! code (ADR-0045), never by a name or by this list.

use std::fmt::Write as _;
use std::io::{BufRead, IsTerminal as _, Write as _};
use std::time::Duration;

use clap::Args;
use folo_discovery::{claimed_name, plain};
use folo_identity::{fingerprint, node_id};
use folo_pairing::request::decode;
use serde_json::{Value, json};

use crate::cli::{EXIT_FAILED, EXIT_NOT_HERE, EXIT_OK, LocationArgs};
use crate::{client, lock, status};

/// How often the request is looked at while the controller's admin decides.
const POLL: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 1000 });
/// The longest line read from a person.
const MAX_LINE: usize = 256;
const REQUEST: &str = "/system/join-request";

/// `folo ask`'s arguments.
#[derive(Args, Debug, Clone, Default)]
pub struct AskArgs {
    /// The controller's fingerprint, as `folo identity` shows it there; without it, pick
    /// one from a list.
    #[arg(value_name = "FINGERPRINT", conflicts_with_all = ["address", "public_key"])]
    pub fingerprint: Option<String>,
    /// The controller's address, for a network without mDNS.
    #[arg(long, value_name = "ADDRESS", requires = "public_key")]
    pub address: Option<String>,
    /// The controller's public key, which goes with its address. It may begin with a hyphen.
    #[arg(
        long = "public-key",
        value_name = "KEY",
        requires = "address",
        allow_hyphen_values = true
    )]
    pub public_key: Option<String>,
    /// Cancel the request that is open instead.
    #[arg(long, conflicts_with_all = ["fingerprint", "address", "public_key"])]
    pub cancel: bool,
    /// The port the node listens on, if not node.toml's.
    #[arg(long, value_name = "PORT")]
    pub port: Option<String>,
}

/// Why the node didn't do it: the API's code, empty without one, and message.
struct Refused {
    code: String,
    message: String,
}

impl From<Refused> for String {
    fn from(refused: Refused) -> Self {
        refused.message
    }
}

/// Sends a request to the running node: method, path below `/api/v1`, body.
type Call<'a> = &'a dyn Fn(&str, &str, &Value) -> Result<Value, Refused>;

fn call(port: u16, method: &str, path: &str, body: &Value) -> Result<Value, Refused> {
    let body = (method != "GET").then(|| {
        if body.is_null() {
            String::new()
        } else {
            body.to_string()
        }
    });
    let path = format!("/api/v1{path}");
    let answer = client::request(port, method, &path, body.as_deref());
    let (status, answer) = answer.map_err(|error| Refused {
        code: String::new(),
        message: format!("the node doesn't answer: {error}"),
    })?;
    let answer: Value = serde_json::from_str(&answer).unwrap_or_default();
    if (200..300).contains(&status) {
        return Ok(answer);
    }
    let error = &answer["error"];
    let message = error["message"].as_str().unwrap_or("the node refused it");
    Err(Refused {
        code: error["code"].as_str().unwrap_or_default().to_owned(),
        message: plain(message),
    })
}

/// Runs `what` against the node of this home, and gives the exit status.
fn with_node(
    location: &LocationArgs,
    port: Option<String>,
    what: impl FnOnce(Call<'_>) -> Result<(), String>,
) -> u8 {
    let place = match status::place_for(location, port) {
        Ok(place) => place,
        Err(failure) => {
            eprintln!("{}", failure.message);
            return failure.status;
        }
    };
    if lock::holder(&place.folders.lock_file()).is_none() {
        eprintln!("no node runs on {}", place.folders.home.display());
        return EXIT_NOT_HERE;
    }
    let port = status::port_of(&place);
    match what(&|method, path, body| call(port, method, path, body)) {
        Ok(()) => EXIT_OK,
        Err(why) => {
            eprintln!("{why}");
            EXIT_FAILED
        }
    }
}

/// A text of the node's answer, as it may be printed.
fn text(value: &Value) -> String {
    plain(value.as_str().unwrap_or_default())
}

/// What a stranger calls itself, always marked as that: a name can look like
/// anything, a fingerprint and a code too (ADR-0058 D3).
fn called(name: &Value) -> String {
    let name = claimed_name(name.as_str().unwrap_or_default());
    if name.is_empty() {
        "no name".into()
    } else {
        format!("calls itself \"{name}\"")
    }
}

fn texts(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().map(text).collect()
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

// ---------------------------------------------------------------- the list

/// The controllers found, for people; with the numbers to pick them by.
fn list(found: &Value, numbered: bool) -> String {
    let controllers = found["controllers"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let mut out = String::new();
    if controllers.is_empty() {
        out.push_str(
            "No controller answered. It must have remote access and discovery on, and be on this network.\n\
             Without mDNS, `folo identity` on the controller shows what `folo ask` needs.\n",
        );
        return out;
    }
    out.push_str(
        "These answered. Anyone on the network can use any name: compare the fingerprint with\n\
         the one that `folo identity` shows on the controller.\n",
    );
    for (index, controller) in controllers.iter().enumerate() {
        let number = if numbered {
            format!("{}. ", index + 1)
        } else {
            String::new()
        };
        let _ = write!(
            out,
            "\n{number}fingerprint {}\n   {}\n   says it is at {}\n",
            text(&controller["fingerprint"]),
            called(&controller["name"]),
            texts(&controller["addresses"]).join(", ")
        );
        if controller["more"] == true {
            out.push_str("   more addresses were claimed for it: some are left out\n");
        }
    }
    if found["more"] == true {
        out.push_str("\nToo many answered: one that is missing here may have been crowded out.\n");
    }
    out
}

/// `folo controllers`: 0 when it searched, 1 on a failure, 3 when no node runs.
#[must_use]
pub fn controllers_command(location: &LocationArgs, port: Option<String>, as_json: bool) -> u8 {
    with_node(location, port, |call| {
        let found = call("POST", "/system/controllers/discover", &Value::Null)?;
        if as_json {
            println!("{}", pretty(&found));
        } else {
            print!("{}", list(&found, false));
        }
        Ok(())
    })
}

// ---------------------------------------------------------------- asking

/// A person at a terminal.
trait Person {
    fn tell(&mut self, what: &str);

    /// Throws away what was typed and not read yet.
    ///
    /// # Errors
    ///
    /// Where that can't be done, so that an old line could pass for an answer.
    fn forget(&mut self) -> std::io::Result<()>;

    /// The next line; empty for one that is too long or has no end.
    fn line(&mut self) -> String;

    /// What they type once they have seen `question`, and nothing from before.
    fn answer(&mut self, question: &str) -> Result<String, String> {
        self.tell(question);
        self.forget().map_err(|error| {
            format!("this terminal can't be asked, as its old input can't be thrown away: {error}")
        })?;
        Ok(self.line())
    }
}

/// The terminal this command runs in.
struct Terminal;

impl Person for Terminal {
    fn tell(&mut self, what: &str) {
        let mut output = std::io::stdout();
        let _ = write!(output, "{what}");
        let _ = output.flush();
    }

    /// A terminal hands lines over one by one, and [`line`](Person::line) reads
    /// each to its end, so all that waits is with the system.
    fn forget(&mut self) -> std::io::Result<()> {
        forget_input()
    }

    fn line(&mut self) -> String {
        read_line(&mut std::io::stdin().lock())
    }
}

/// Reads a line to its end, however long it is, so that its rest answers no
/// later question.
fn read_line(input: &mut dyn BufRead) -> String {
    let mut line = Vec::new();
    loop {
        let read = match input.fill_buf() {
            Ok(read) if !read.is_empty() => read,
            // Without its end it was never entered
            _ => return String::new(),
        };
        let end = read.iter().position(|&byte| byte == b'\n');
        let taken = end.map_or(read.len(), |end| end + 1);
        let room = MAX_LINE.saturating_sub(line.len());
        line.extend_from_slice(&read[..taken.min(room)]);
        input.consume(taken);
        if end.is_some() {
            break;
        }
    }
    // A cut line is no answer
    if line.last() != Some(&b'\n') {
        return String::new();
    }
    let line = String::from_utf8(line).unwrap_or_default();
    line.trim().to_owned()
}

#[cfg(windows)]
#[allow(unsafe_code)] // one Win32 call on this process's own standard input
fn forget_input() -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle as _;
    let input = std::io::stdin().as_raw_handle();
    // SAFETY: standard input's handle stays open for the whole process, and the
    // call takes no pointer to memory of ours
    if unsafe { windows_sys::Win32::System::Console::FlushConsoleInputBuffer(input) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(unix)]
fn forget_input() -> std::io::Result<()> {
    use rustix::termios::{QueueSelector, tcflush};
    tcflush(std::io::stdin(), QueueSelector::IFlush).map_err(Into::into)
}

/// The node id a typed fingerprint stands for: all of it, or nothing.
fn id_of(typed: &str) -> Option<String> {
    let id: String = typed.trim().to_lowercase().replace('-', "");
    let whole = id.len() == 16 && id.bytes().all(|b| matches!(b, b'a'..=b'z' | b'2'..=b'7'));
    whole.then_some(id)
}

/// The body that asks a controller of the list.
fn request_for(controller: &Value) -> Value {
    let addresses = controller["addresses"].as_array().cloned();
    let mut addresses = addresses.unwrap_or_default().into_iter();
    json!({
        "address": addresses.next(),
        "addresses": addresses.collect::<Vec<_>>(),
        "public_key": controller["public_key"],
        "name": controller["name"],
    })
}

/// The controller to ask, found by its fingerprint or picked by a person.
fn pick(call: Call<'_>, wanted: Option<&str>, person: &mut dyn Person) -> Result<Value, String> {
    let wanted = match wanted.map(|typed| (typed, id_of(typed))) {
        None => None,
        Some((_, Some(id))) => Some(id),
        Some((_, None)) => {
            return Err("a fingerprint has 16 letters and digits, such as k3xq-2mfa-q7tc-4pzr; a name can't be used".into());
        }
    };
    person.tell("Looking for controllers...\n");
    // For one controller, answers for others take no place in the search
    let body = wanted.as_ref().map_or(Value::Null, |id| json!({"id": id}));
    let found = call("POST", "/system/controllers/discover", &body)?;
    let controllers = found["controllers"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    if let Some(id) = wanted {
        let controller = controllers.iter().find(|c| c["id"] == id.as_str());
        // All answers of this search are for the one entry, however many came
        if controller.is_some_and(|c| c["more"] == true) || found["more"] == true {
            person.tell(
                "Many claim to be this controller, so its real address may be missing. If asking fails,\n\
                 use --address and --public-key as `folo identity` shows them there, or an invite.\n",
            );
        }
        return controller.map(request_for).ok_or_else(|| {
            format!(
                "no controller with the fingerprint {} answered; try again, or use --address and --public-key",
                fingerprint(&id)
            )
        });
    }
    person.tell(&list(&found, true));
    if controllers.is_empty() {
        return Err("nobody was asked".into());
    }
    let typed = person.answer("\nThe number of the one to ask, or Enter for none: ")?;
    let picked = typed.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
    let controller = picked.and_then(|index| controllers.get(index));
    controller
        .map(request_for)
        .ok_or_else(|| "nobody was asked".into())
}

/// Asks the controller that `body` names, whose node id is `wanted`, and stays
/// until the request ends. Another window can start one of its own meanwhile, and
/// nobody here is asked about that.
fn ask(call: Call<'_>, body: &Value, wanted: &str, person: &mut dyn Person) -> Result<(), String> {
    person.tell("Connecting... wait for the code; what is typed before it doesn't count.\n");
    let mut asked = call("POST", REQUEST, body).map_err(|refused| {
        if refused.code == "request_open" {
            return "a request is open already; `folo ask --cancel` ends it".to_owned();
        }
        refused.message
    })?;
    let mut shown: Option<String> = None;
    let mut waiting = false;
    loop {
        let code = asked["verification_code"].as_str().map(plain);
        let other = asked["controller"]["id"] != wanted;
        if other || (code.is_some() && shown.is_some() && code != shown) {
            return Err("another request was made on this computer meanwhile".into());
        }
        let controller = &asked["controller"];
        let id = fingerprint(&text(&controller["id"]));
        match (asked["state"].as_str().unwrap_or_default(), code) {
            ("pending", Some(code)) => {
                // The node takes a confirmation at once, so this is asked only once
                if shown.is_some() {
                    return Err("the node didn't take the confirmation".into());
                }
                let (first, last) = code.split_at_checked(3).unwrap_or((&code, ""));
                person.tell(&format!(
                    "\nThe controller {id} answered. The code here is\n\n    {first} {last}\n\n\
                     Look at the controller's own screen, under Sources, Requests, or ask someone who sees it.\n\
                     If the code there is another one, or there is none, someone may be in between.\n"
                ));
                let typed = person.answer(
                    "Type yes if both codes are the same; anything else stops the request: ",
                );
                if !typed
                    .as_ref()
                    .is_ok_and(|typed| typed.eq_ignore_ascii_case("yes"))
                {
                    // Gone already is what was wanted
                    if let Err(refused) = call("DELETE", REQUEST, &json!({}))
                        && refused.code != "not_found"
                    {
                        return Err(refused.message);
                    }
                    typed?;
                    return Err("Stopped. Nothing was paired.".into());
                }
                let body = json!({"verification_code": code});
                match call("POST", "/system/join-request/confirm", &body) {
                    // It ended meanwhile, and the next answer says why
                    Err(refused) if refused.code != "not_pending" => return Err(refused.message),
                    Err(_) => {}
                    Ok(_) => shown = Some(code),
                }
            }
            ("connecting", _) => std::thread::sleep(POLL),
            ("confirmed", _) => {
                if !waiting {
                    person.tell("Confirmed here. Now an admin approves it on the controller...\n");
                    waiting = true;
                }
                std::thread::sleep(POLL);
            }
            ("connected", _) => {
                let name = called(&controller["name"]);
                person.tell(&format!("Paired with controller {id} ({name}).\n"));
                return Ok(());
            }
            ("rejected", _) => {
                return Err("The controller rejected it: someone there said no, or it takes no more requests for now. An invite works at any time (`folo join`).".into());
            }
            (_, _) => {
                let why = text(&asked["message"]);
                return Err(format!("The request ended: {why}. Nothing was paired."));
            }
        }
        asked = call("GET", REQUEST, &Value::Null).map_err(|refused| {
            if refused.code == "not_found" {
                return "The request was cancelled. Nothing was paired.".to_owned();
            }
            refused.message
        })?;
    }
}

/// `folo ask`: 0 when paired, or cancelled with `--cancel`; 1 when it was
/// refused, stopped or failed; 3 when no node runs.
#[must_use]
pub fn ask_command(location: &LocationArgs, args: AskArgs) -> u8 {
    with_node(location, args.port, |call| {
        if args.cancel {
            call("DELETE", REQUEST, &json!({}))?;
            println!("cancelled");
            return Ok(());
        }
        let stdin = std::io::stdin();
        // So that a person is asked, and sees the code: a pipe or a file is most
        // likely a mistake. A program that wants to can confirm anyway, as with
        // a pseudo-terminal or the loopback API (ADR-0058 D7)
        if !(stdin.is_terminal() && std::io::stdout().is_terminal()) {
            return Err("`folo ask` needs a terminal for its input and output, as it asks a person to compare the code; `folo join` takes an invite without one".into());
        }
        let mut person = Terminal;
        // Known before anyone is asked: the code's question depends on it
        person.forget().map_err(|error| {
            format!(
                "`folo ask` can't use this terminal ({error}); on Windows, use PowerShell or cmd"
            )
        })?;
        let body = match (args.address, args.public_key) {
            (Some(address), Some(key)) => json!({"address": address, "public_key": key}),
            _ => pick(call, args.fingerprint.as_deref(), &mut person)?,
        };
        let key = decode(body["public_key"].as_str().unwrap_or_default());
        let id = node_id(&key.ok_or("that isn't a controller's public key")?);
        ask(call, &body, &id, &mut person)
    })
}

// ---------------------------------------------------------------- the controller

/// What a person at a source needs of this controller.
fn identity(controller: &Value) -> String {
    let addresses = texts(&controller["addresses"]);
    let key = text(&controller["public_key"]);
    let mut out = String::new();
    let mut line = |label: &str, value: &str| {
        let _ = writeln!(out, "{label:<13}{value}");
    };
    let name = text(&controller["name"]);
    line("name", if name.is_empty() { "(none)" } else { &name });
    line("fingerprint", &text(&controller["fingerprint"]));
    line("public key", &key);
    for (index, address) in addresses.iter().enumerate() {
        line(if index == 0 { "address" } else { "" }, address);
    }
    match addresses.first() {
        None => out.push_str(
            "\nNo source can reach this controller: add its name or address to remote_access.allowed_hosts.\n",
        ),
        Some(address) if address.starts_with("127.") => out.push_str(
            "\nOnly sources on this computer can reach it: remote access is off.\n",
        ),
        Some(address) => {
            let _ = write!(
                out,
                "\nOn the source, compare the fingerprint in `folo ask`, or give it all:\n  \
                 folo ask --address {address} --public-key={key}\n"
            );
        }
    }
    out
}

/// `folo identity`: 0 when printed, 1 on a failure, 3 when no node runs.
#[must_use]
pub fn identity_command(location: &LocationArgs, port: Option<String>, as_json: bool) -> u8 {
    with_node(location, port, |call| {
        let controller = call("GET", "/system/identity", &Value::Null)?;
        if as_json {
            println!("{}", pretty(&controller));
        } else {
            print!("{}", identity(&controller));
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use super::*;

    const ID: &str = "k3xq2mfaq7tc4pzr";

    fn controller(id: &str, name: &str) -> Value {
        json!({
            "id": id,
            "fingerprint": fingerprint(id),
            "public_key": "key",
            "name": name,
            "addresses": ["tv.local:8777", "10.0.0.5:8777"],
            "more": false,
            "last_seen": 7,
        })
    }

    fn asked(state: &str) -> Value {
        let mut asked = json!({"controller": {"id": ID, "name": "TV"}, "state": state});
        if ["pending", "confirmed"].contains(&state) {
            asked["verification_code"] = json!("012345");
        }
        asked
    }

    /// A person who types `typed`, a line for each question. An impatient one
    /// has typed `yes` before each of them too.
    struct Typist<'a> {
        waiting: Vec<u8>,
        impatient: bool,
        typed: &'a [u8],
        seen: String,
    }

    impl Person for Typist<'_> {
        fn tell(&mut self, what: &str) {
            self.seen.push_str(what);
            if self.impatient {
                self.waiting.extend_from_slice(b"yes\n");
            }
        }

        fn forget(&mut self) -> std::io::Result<()> {
            self.waiting.clear();
            Ok(())
        }

        fn line(&mut self) -> String {
            if self.waiting.is_empty() {
                return read_line(&mut self.typed);
            }
            read_line(&mut std::mem::take(&mut self.waiting).as_slice())
        }
    }

    /// Plays a node that gives `answers` one after another, and a person who
    /// types `typed`: how it ended, what was sent, and what they saw.
    fn play(
        answers: Vec<Result<Value, &str>>,
        typed: &str,
        what: impl FnOnce(Call<'_>, &mut dyn Person) -> Result<(), String>,
    ) -> (Result<(), String>, Vec<String>, String) {
        let answers = RefCell::new(VecDeque::from(answers));
        let sent = RefCell::new(Vec::new());
        let call = |method: &str, path: &str, body: &Value| {
            let request = if body.is_null() {
                format!("{method} {path}")
            } else {
                format!("{method} {path} {body}")
            };
            sent.borrow_mut().push(request);
            let answer = answers.borrow_mut().pop_front().expect("an answer is left");
            answer.map_err(|code| Refused {
                code: code.into(),
                message: format!("refused: {code}"),
            })
        };
        let mut person = Typist {
            waiting: Vec::new(),
            impatient: true,
            typed: typed.as_bytes(),
            seen: String::new(),
        };
        let ended = what(&call, &mut person);
        assert!(answers.borrow().is_empty(), "an answer wasn't asked for");
        (ended, sent.into_inner(), person.seen)
    }

    fn play_ask(
        answers: Vec<Result<Value, &str>>,
        typed: &str,
    ) -> (Result<(), String>, Vec<String>, String) {
        play(answers, typed, |call, person| {
            ask(call, &json!({}), ID, person)
        })
    }

    #[test]
    fn a_confirmed_and_approved_request_pairs() {
        let (ended, sent, seen) = play_ask(
            vec![
                Ok(asked("connecting")),
                Ok(asked("pending")),
                Ok(Value::Null),
                Ok(asked("confirmed")),
                Ok(asked("confirmed")),
                Ok(asked("connected")),
            ],
            "yes\n",
        );
        assert_eq!(ended, Ok(()));
        assert_eq!(
            sent[2],
            "POST /system/join-request/confirm {\"verification_code\":\"012345\"}"
        );
        assert!(seen.contains("012 345"), "{seen}");
        assert_eq!(seen.matches("Confirmed here").count(), 1);
        assert!(seen.contains("Paired with controller k3xq-2mfa-q7tc-4pzr (calls itself \"TV\")"));
    }

    /// M2 of the review: the person of these tests always types `yes` before the
    /// code is shown too, which must count for nothing.
    #[test]
    fn a_yes_from_before_the_code_confirms_nothing() {
        let (ended, sent, seen) = play_ask(
            vec![
                Ok(asked("connecting")),
                Ok(asked("pending")),
                Ok(Value::Null),
            ],
            "",
        );
        assert_eq!(ended, Err("Stopped. Nothing was paired.".into()));
        assert_eq!(sent[2], "DELETE /system/join-request {}");
        let connecting = seen.find("Connecting").expect("it says that it connects");
        assert!(connecting < seen.find("012 345").expect("the code"));
    }

    /// A terminal that can't be emptied confirms nothing either, and the request
    /// doesn't stay open.
    #[test]
    fn a_terminal_that_keeps_old_input_isnt_asked() {
        struct Stuck;
        impl Person for Stuck {
            fn tell(&mut self, _: &str) {}
            fn forget(&mut self) -> std::io::Result<()> {
                Err(std::io::ErrorKind::Unsupported.into())
            }
            fn line(&mut self) -> String {
                "yes".into()
            }
        }
        let (ended, sent, _) = play(
            vec![Ok(asked("pending")), Ok(Value::Null)],
            "",
            |call, _| ask(call, &json!({}), ID, &mut Stuck),
        );
        assert!(ended.unwrap_err().contains("old input"));
        assert_eq!(sent[1], "DELETE /system/join-request {}");
    }

    #[test]
    fn a_line_is_read_to_its_end_or_is_no_answer() {
        let long = format!("yes{}\nno\n", " ".repeat(MAX_LINE));
        let mut input = long.as_bytes();
        // Neither the cut line nor its rest is an answer
        assert_eq!(read_line(&mut input), "");
        assert_eq!(read_line(&mut input), "no");
        assert_eq!(read_line(&mut input), "");
        assert_eq!(read_line(&mut "yes".as_bytes()), "", "never entered");
        assert_eq!(read_line(&mut " yes\r\n".as_bytes()), "yes");
        let mut small = std::io::BufReader::with_capacity(2, "yes\nno\n".as_bytes());
        assert_eq!(read_line(&mut small), "yes");
        assert_eq!(read_line(&mut small), "no");
    }

    /// Only the word itself confirms: no Enter, no `y`, no end of the input.
    #[test]
    fn anything_but_yes_cancels() {
        for typed in ["\n", "", "yes", "y\n", "no\n", "012345\n", "yes please\n"] {
            let (ended, sent, _) = play_ask(vec![Ok(asked("pending")), Ok(Value::Null)], typed);
            assert_eq!(
                ended,
                Err("Stopped. Nothing was paired.".into()),
                "{typed:?}"
            );
            assert_eq!(sent[1], "DELETE /system/join-request {}");
        }
    }

    #[test]
    fn a_request_that_ends_says_why() {
        let mut failed = asked("failed");
        failed["message"] = json!("nobody approved it\u{1b}[2J in time");
        let (ended, _, _) = play_ask(
            vec![Ok(asked("pending")), Err("not_pending"), Ok(failed)],
            "yes\n",
        );
        assert_eq!(
            ended.unwrap_err(),
            "The request ended: nobody approved it[2J in time. Nothing was paired."
        );
        let (ended, _, _) = play_ask(vec![Ok(asked("rejected"))], "");
        assert!(ended.unwrap_err().contains("rejected"));
        let (ended, _, _) = play_ask(vec![Err("request_open")], "");
        assert!(ended.unwrap_err().contains("--cancel"));
        let (ended, _, _) = play_ask(vec![Err("already_paired")], "");
        assert_eq!(ended.unwrap_err(), "refused: already_paired");
    }

    /// Another window's request never goes on under this one's confirmation.
    #[test]
    fn another_code_ends_it() {
        let mut other = asked("pending");
        other["verification_code"] = json!("999999");
        let (ended, sent, _) = play_ask(
            vec![Ok(asked("pending")), Ok(Value::Null), Ok(other)],
            "yes\nyes\n",
        );
        assert!(ended.unwrap_err().contains("another request"));
        assert_eq!(sent.len(), 3);
        // Also before any code was shown here
        let mut other = asked("pending");
        other["controller"]["id"] = json!("aaaaaaaaaaaaaaaa");
        let (ended, sent, seen) = play_ask(vec![Ok(asked("connecting")), Ok(other)], "yes\n");
        assert!(ended.unwrap_err().contains("another request"));
        assert!(sent.len() == 2 && !seen.contains("012 345"));
    }

    #[test]
    fn a_controller_is_picked_by_its_fingerprint_or_number_only() {
        let other = "aaaaaaaaaaaaaaaa";
        let found = json!({
            "controllers": [controller(other, "TV"), controller(ID, "TV")],
            "more": false,
        });
        let choose = |wanted: Option<&str>, typed: &str| {
            let mut picked = None;
            let answers = vec![Ok(found.clone())];
            let (ended, _, seen) = play(answers, typed, |call, person| {
                picked = Some(pick(call, wanted, person)?);
                Ok(())
            });
            (ended.map(|()| picked.unwrap()), seen)
        };
        let expected = json!({
            "address": "tv.local:8777",
            "addresses": ["10.0.0.5:8777"],
            "public_key": "key",
            "name": "TV",
        });
        for typed in ["k3xq-2mfa-q7tc-4pzr", "K3XQ2MFAQ7TC4PZR"] {
            assert_eq!(choose(Some(typed), "").0, Ok(expected.clone()));
        }
        let (picked, seen) = choose(None, "2\n");
        assert_eq!(picked, Ok(expected));
        assert!(seen.contains("1. fingerprint aaaa-aaaa-aaaa-aaaa\n   calls itself \"TV\""));
        assert!(seen.contains("Anyone on the network can use any name"));
        for typed in ["", "0\n", "3\n", "TV\n"] {
            assert_eq!(choose(None, typed).0, Err("nobody was asked".into()));
        }
        assert!(choose(Some("bbbb-bbbb-bbbb-bbbb"), "").0.is_err());
        // Neither a name nor a part of a fingerprint is searched for
        for typed in ["TV", "k3xq", "k3xq-2mfa-q7tc-4pz1", ""] {
            let (ended, sent, _) = play(vec![], "", |call, person| {
                pick(call, Some(typed), person).map(|_| ())
            });
            assert!(ended.is_err() && sent.is_empty(), "{typed}");
        }
    }

    /// D2 of the delta review: a flood for the one fingerprint is told, whichever
    /// of its two marks says so, and the controller is asked all the same.
    #[test]
    fn a_flood_for_one_fingerprint_is_told() {
        for (full, cut) in [(false, false), (true, false), (false, true)] {
            let mut entry = controller(ID, "TV");
            entry["more"] = json!(cut);
            let found = json!({"controllers": [entry], "more": full});
            let (ended, sent, seen) = play(vec![Ok(found)], "", |call, person| {
                pick(call, Some(ID), person).map(|_| ())
            });
            assert_eq!(ended, Ok(()));
            assert!(
                sent[0].ends_with(&format!("{{\"id\":\"{ID}\"}}")),
                "{sent:?}"
            );
            assert_eq!(seen.contains("Many claim to be"), full || cut, "{seen}");
        }
    }

    #[test]
    fn a_list_prints_no_control_characters() {
        let forged = "TV\u{1b}[31m\r\n\n2. Real one\u{202e}";
        let found = json!({"controllers": [controller(ID, forged)], "more": true});
        let shown = list(&found, true);
        assert!(
            shown.contains("\n   calls itself \"TV[31m 2. Real one\"\n"),
            "{shown}"
        );
        let odd = |c: char| (c.is_control() && c != '\n') || c == '\u{202e}';
        assert!(!shown.contains(odd));
        assert!(shown.contains("crowded out"));
        let none = json!({"controllers": [], "more": false});
        assert!(list(&none, false).starts_with("No controller answered"));
    }

    /// M1 of the review: a name that copies another entry's fingerprint, or a code.
    #[test]
    fn a_name_never_stands_where_a_fingerprint_or_code_does() {
        let own = "aaaaaaaaaaaaaaaa";
        for (name, shown) in [
            ("k3xq-2mfa-q7tc-4pzr", "no name"),
            ("TV fingerprint k3xq-2mfa-q7tc-4pzr", "no name"),
            ("", "no name"),
            ("012 345", "calls itself \"012 345\""),
        ] {
            let found = json!({"controllers": [controller(own, name)], "more": false});
            let list = list(&found, true);
            let entry = format!("\n1. fingerprint aaaa-aaaa-aaaa-aaaa\n   {shown}\n");
            assert!(list.contains(&entry), "{list}");
            assert!(!list.contains("k3xq"), "{list}");
        }
        assert!(identity(&controller(ID, "")).starts_with("name         (none)\n"));
    }

    #[test]
    fn a_controller_says_what_to_type() {
        let shown = identity(&controller(ID, "TV"));
        assert!(shown.contains("fingerprint  k3xq-2mfa-q7tc-4pzr\n"));
        assert!(shown.contains("folo ask --address tv.local:8777 --public-key=key\n"));
        let mut here = controller(ID, "TV");
        here["addresses"] = json!(["127.0.0.1:8777"]);
        assert!(identity(&here).contains("remote access is off"));
        here["addresses"] = json!([]);
        assert!(identity(&here).contains("allowed_hosts"));
    }
}
