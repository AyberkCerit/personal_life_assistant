//! Notifications on a Linux desktop (user test finding B-01): `org.freedesktop.Notifications` over
//! D-Bus. One thread owns the connection and does the talking, so a service that is slow or hangs
//! never holds up the scheduler. The connection stays open while PLA runs: a desktop drops the
//! buttons of a program that left the bus.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::OnceLock;
use std::time::Duration;

use zbus::blocking::connection::Builder;
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::Value;
use zbus::{MatchRule, Message};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// How long the service may take to answer one call.
const ANSWER_WITHIN: Duration = Duration::from_secs(5);

/// What a click or a button does, by the action's name; `default` is a click on the notification.
pub type OnAction = Box<dyn Fn(&str) + Send>;

/// One notification. `body` is PLA's own text: a desktop may read markup in it, so what the user
/// wrote belongs in `title`.
#[derive(Default)]
pub struct Toast {
    pub title: String,
    pub body: String,
    /// Name and label of each action.
    pub actions: Vec<(&'static str, &'static str)>,
    /// Stays on the screen until it is answered.
    pub stays: bool,
    pub on_action: Option<OnAction>,
    /// What `Desktop::withdraw` knows it by.
    pub name: Option<String>,
}

type Answer = Result<(), String>;

enum Job {
    Show(Toast, Option<Sender<Answer>>),
    Withdraw(Vec<String>),
    Ask(Sender<Answer>),
    /// From the bus: the service `by` says what happened to its notification `id`.
    Action {
        by: String,
        id: u32,
        action: String,
    },
    Closed {
        by: String,
        id: u32,
    },
    /// The bus is gone; the next notification connects again.
    Lost,
}

pub struct Desktop {
    jobs: Sender<Job>,
    answer_within: Duration,
}

impl Desktop {
    /// `address` is a bus of a test's own; `None` is the user's session bus.
    pub fn start(address: Option<String>, answer_within: Duration) -> Self {
        let (jobs, rx) = channel();
        let talker = Talker::new(address, answer_within, jobs.clone());
        std::thread::Builder::new().name("pla-notify".into()).spawn(move || talker.run(rx)).expect("spawn the notification thread");
        Self { jobs, answer_within }
    }

    /// Shows `toast` without waiting for it; a failure goes to the log.
    pub fn show(&self, toast: Toast) {
        let _ = self.jobs.send(Job::Show(toast, None));
    }

    /// Takes the notifications called `names` off the screen, without waiting for it.
    pub fn withdraw(&self, names: Vec<String>) {
        let _ = self.jobs.send(Job::Withdraw(names));
    }

    /// Shows `toast` and says whether the desktop took it.
    pub fn deliver(&self, toast: Toast) -> Answer {
        self.wait(|tx| Job::Show(toast, Some(tx)))
    }

    /// Whether a notification service answers.
    pub fn answers(&self) -> Answer {
        self.wait(Job::Ask)
    }

    fn wait(&self, job: impl FnOnce(Sender<Answer>) -> Job) -> Answer {
        let (tx, rx) = channel();
        let _ = self.jobs.send(job(tx));
        // twice: the thread may be in the middle of another call
        rx.recv_timeout(self.answer_within * 2).unwrap_or_else(|_| Err("the notification service does not answer".to_owned()))
    }
}

/// The desktop's own service. Unit tests never reach it: they start a `Desktop` on a private bus.
pub fn desktop() -> &'static Desktop {
    static DESKTOP: OnceLock<Desktop> = OnceLock::new();
    DESKTOP.get_or_init(|| Desktop::start(None, ANSWER_WITHIN))
}

/// A notification on the screen that can still be answered or taken away.
struct Waiting {
    name: Option<String>,
    on_action: Option<OnAction>,
}

struct Talker {
    address: Option<String>,
    answer_within: Duration,
    jobs: Sender<Job>,
    bus: Option<Connection>,
    /// The notifications that can still be answered. By the service's name on the bus as well: one
    /// that starts again counts its ids from the beginning.
    waiting: HashMap<(String, u32), Waiting>,
    failing: bool,
}

impl Talker {
    fn new(address: Option<String>, answer_within: Duration, jobs: Sender<Job>) -> Self {
        Self { address, answer_within, jobs, bus: None, waiting: HashMap::new(), failing: false }
    }

    fn run(mut self, rx: Receiver<Job>) {
        for job in rx {
            match job {
                Job::Show(toast, answer) => {
                    let shown = self.show(toast).map_err(|e| e.to_string());
                    if self.starts_failing(&shown) {
                        crate::applog::error(&format!("notification failed: {}", shown.as_ref().unwrap_err()));
                    }
                    if let Some(answer) = answer {
                        let _ = answer.send(shown);
                    }
                }
                Job::Withdraw(names) => self.withdraw(&names),
                Job::Ask(answer) => {
                    let _ = answer.send(self.call("GetServerInformation", &()).map(drop).map_err(|e| e.to_string()));
                }
                Job::Action { by, id, action } => {
                    if let Some(on_action) = self.waiting.get(&(by, id)).and_then(|w| w.on_action.as_ref()) {
                        on_action(&action);
                    }
                }
                Job::Closed { by, id } => drop(self.waiting.remove(&(by, id))),
                Job::Lost => {
                    self.bus = None;
                    self.waiting.clear();
                }
            }
        }
    }

    /// Without a service every reminder would fail the same way: the log hears of the first only.
    fn starts_failing(&mut self, shown: &Answer) -> bool {
        !std::mem::replace(&mut self.failing, shown.is_err()) && self.failing
    }

    fn show(&mut self, toast: Toast) -> zbus::Result<()> {
        let actions: Vec<&str> = toast.actions.iter().flat_map(|(name, label)| [*name, *label]).collect();
        // critical and never expiring: either alone goes away by itself on some desktops
        let (urgency, expires) = if toast.stays { (2u8, 0i32) } else { (1, -1) };
        let hints = HashMap::from([("urgency", Value::from(urgency))]);
        let reply = self.call("Notify", &("PLA", 0u32, "", toast.title.as_str(), toast.body.as_str(), actions, hints, expires))?;
        let id: u32 = reply.body().deserialize()?;
        if toast.on_action.is_some() || toast.name.is_some() {
            let by = reply.header().sender().map(ToString::to_string).unwrap_or_default();
            self.waiting.insert((by, id), Waiting { name: toast.name, on_action: toast.on_action });
        }
        Ok(())
    }

    /// Asked of the very program that showed it: a service that started again counts its ids from the
    /// beginning, and would close another notification. What it answers does not matter: one that is
    /// gone already is what was wanted.
    fn withdraw(&mut self, names: &[String]) {
        let Some(bus) = self.bus.clone() else { return };
        let gone: Vec<(String, u32)> =
            self.waiting.iter().filter(|(_, w)| w.name.as_ref().is_some_and(|n| names.contains(n))).map(|(key, _)| key.clone()).collect();
        for (by, id) in gone {
            let _ = bus.call_method(Some(by.as_str()), PATH, Some(SERVICE), "CloseNotification", &(id,));
            self.waiting.remove(&(by, id));
        }
    }

    fn call<B: serde::Serialize + zbus::zvariant::DynamicType>(&mut self, method: &str, body: &B) -> zbus::Result<Message> {
        let bus = match &self.bus {
            Some(bus) => bus.clone(),
            None => {
                let bus = self.connect()?;
                self.bus = Some(bus.clone());
                bus
            }
        };
        bus.call_method(Some(SERVICE), PATH, Some(SERVICE), method, body)
    }

    fn connect(&self) -> zbus::Result<Connection> {
        let builder = match &self.address {
            Some(address) => Builder::address(address.as_str())?,
            None if cfg!(test) => return Err(zbus::Error::Failure("a test has no desktop".to_owned())),
            None => Builder::session()?,
        };
        let bus = builder.method_timeout(self.answer_within).build()?;
        let rule = MatchRule::builder().msg_type(Type::Signal).interface(SERVICE)?.path(PATH)?.build();
        let signals = MessageIterator::for_match_rule(rule, &bus, None)?;
        let jobs = self.jobs.clone();
        // Told through the queue: a press that comes with the answer to `Notify` is read after it.
        std::thread::Builder::new().name("pla-notify-signals".into()).spawn(move || {
            for signal in signals {
                let Ok(signal) = signal else { break };
                if let Some(job) = heard(&signal) {
                    let _ = jobs.send(job);
                }
            }
            let _ = jobs.send(Job::Lost);
        })?;
        Ok(bus)
    }
}

/// What a signal of the service says, when it is one PLA reads.
fn heard(signal: &Message) -> Option<Job> {
    let header = signal.header();
    let by = header.sender()?.to_string();
    match header.member()?.as_str() {
        "ActionInvoked" => signal.body().deserialize::<(u32, String)>().ok().map(|(id, action)| Job::Action { by, id, action }),
        "NotificationClosed" => signal.body().deserialize::<(u32, u32)>().ok().map(|(id, _why)| Job::Closed { by, id }),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};
    use std::time::Instant;

    use super::*;

    /// A bus only this test is on; the user's session bus is never touched.
    pub(crate) struct PrivateBus {
        daemon: Child,
        pub(crate) address: String,
        _dir: tempfile::TempDir,
    }

    impl PrivateBus {
        /// `None` (the test is skipped) where `dbus-daemon` is not installed.
        pub(crate) fn start() -> Option<Self> {
            let dir = tempfile::tempdir().unwrap();
            let config = dir.path().join("bus.conf");
            // no service folders: nothing real is started for a name that has no owner
            let text = format!(
                r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:dir={}</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>"#,
                dir.path().display()
            );
            std::fs::write(&config, text).unwrap();
            let spawned = Command::new("dbus-daemon")
                .arg(format!("--config-file={}", config.display()))
                .args(["--nofork", "--print-address=1"])
                .stdout(Stdio::piped())
                .spawn();
            let Ok(mut daemon) = spawned else {
                eprintln!("skipped: no dbus-daemon here");
                return None;
            };
            let mut address = String::new();
            BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();
            let address = address.trim().to_owned();
            assert!(address.starts_with("unix:"), "the private bus did not start: {address:?}");
            Some(Self { daemon, address, _dir: dir })
        }
    }

    impl Drop for PrivateBus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
        }
    }

    /// What the service was asked to show.
    #[derive(Debug, Clone)]
    pub(crate) struct Shown {
        pub(crate) id: u32,
        pub(crate) title: String,
        pub(crate) body: String,
        pub(crate) actions: Vec<String>,
        pub(crate) urgency: Option<u8>,
        pub(crate) expires: i32,
    }

    struct Service {
        shown: Sender<Shown>,
        closed: Sender<u32>,
        next: u32,
        takes: Duration,
    }

    #[zbus::interface(name = "org.freedesktop.Notifications")]
    impl Service {
        #[allow(clippy::too_many_arguments)] // the specification's own
        fn notify(
            &mut self,
            _app: String,
            _replaces: u32,
            _icon: String,
            title: String,
            body: String,
            actions: Vec<String>,
            hints: HashMap<String, zbus::zvariant::OwnedValue>,
            expires: i32,
        ) -> u32 {
            std::thread::sleep(self.takes);
            self.next += 1;
            let urgency = hints.get("urgency").and_then(|v| u8::try_from(v).ok());
            let _ = self.shown.send(Shown { id: self.next, title, body, actions, urgency, expires });
            self.next
        }

        fn close_notification(&self, id: u32) {
            let _ = self.closed.send(id);
        }

        fn get_server_information(&self) -> (String, String, String, String) {
            ("fake".into(), "PLA".into(), "1".into(), "1.2".into())
        }
    }

    /// A notification service on `bus` that takes `takes` for each notification.
    pub(crate) fn service(bus: &PrivateBus, takes: Duration) -> (Connection, Receiver<Shown>) {
        let (conn, shown, _closed) = closing_service(bus, takes);
        (conn, shown)
    }

    /// As `service`, and the ids it was asked to close.
    fn closing_service(bus: &PrivateBus, takes: Duration) -> (Connection, Receiver<Shown>, Receiver<u32>) {
        let ((shown, rx), (closed, closed_rx)) = (channel(), channel());
        let service = Service { shown, closed, next: 0, takes };
        let conn = Builder::address(bus.address.as_str()).unwrap().serve_at(PATH, service).unwrap().name(SERVICE).unwrap().build().unwrap();
        (conn, rx, closed_rx)
    }

    /// The user presses `action` of notification `id`.
    pub(crate) fn press(service: &Connection, id: u32, action: &str) {
        service.emit_signal(None::<&str>, PATH, SERVICE, "ActionInvoked", &(id, action)).unwrap();
    }

    pub(crate) const SOON: Duration = Duration::from_secs(5);

    fn toast(title: &str, pressed: &Sender<String>) -> Toast {
        let pressed = pressed.clone();
        Toast { title: title.into(), on_action: Some(Box::new(move |a| pressed.send(a.to_owned()).unwrap())), ..Toast::default() }
    }

    #[test]
    fn a_press_reaches_the_notification_it_was_made_on() {
        let Some(bus) = PrivateBus::start() else { return };
        let (service, shown) = service(&bus, Duration::ZERO);
        let desktop = Desktop::start(Some(bus.address.clone()), SOON);
        let ((tx1, first), (tx2, second)) = (channel(), channel());
        assert_eq!(desktop.deliver(toast("bir", &tx1)), Ok(()));
        assert_eq!(desktop.deliver(toast("iki", &tx2)), Ok(()));
        let ids: Vec<u32> = shown.try_iter().map(|s| s.id).collect();
        press(&service, 99, "default"); // another program's
        press(&service, ids[1], "default");
        assert_eq!(second.recv_timeout(SOON).unwrap(), "default");
        assert!(first.try_recv().is_err());

        // once closed it cannot be answered any more
        service.emit_signal(None::<&str>, PATH, SERVICE, "NotificationClosed", &(ids[0], 2u32)).unwrap();
        press(&service, ids[0], "default");
        press(&service, ids[1], "again");
        assert_eq!(second.recv_timeout(SOON).unwrap(), "again");
        assert!(first.try_recv().is_err());
    }

    #[test]
    fn a_notification_is_taken_away_by_its_name() {
        let Some(bus) = PrivateBus::start() else { return };
        let (service, shown, closed) = closing_service(&bus, Duration::ZERO);
        let desktop = Desktop::start(Some(bus.address.clone()), SOON);
        let (tx, pressed) = channel();
        for name in ["t1", "t2"] {
            desktop.deliver(Toast { name: Some(name.into()), ..toast(name, &tx) }).unwrap();
        }
        let ids: Vec<u32> = shown.try_iter().map(|s| s.id).collect();
        desktop.withdraw(vec!["t2".into(), "never shown".into()]);
        assert_eq!(closed.recv_timeout(SOON).unwrap(), ids[1]);
        press(&service, ids[1], "too late");
        press(&service, ids[0], "done");
        assert_eq!(pressed.recv_timeout(SOON).unwrap(), "done", "the other one can still be answered");
        desktop.withdraw(vec!["t2".into()]);
        assert_eq!(desktop.answers(), Ok(()));
        assert!(closed.try_recv().is_err(), "closed once");
    }

    #[test]
    fn another_program_cannot_answer_for_the_service() {
        // nor can a service that started again: its ids begin from 1 once more
        let Some(bus) = PrivateBus::start() else { return };
        let (service, shown) = service(&bus, Duration::ZERO);
        let desktop = Desktop::start(Some(bus.address.clone()), SOON);
        let (tx, pressed) = channel();
        desktop.deliver(toast("bir", &tx)).unwrap();
        let id = shown.recv_timeout(SOON).unwrap().id;
        let other = Builder::address(bus.address.as_str()).unwrap().build().unwrap();
        press(&other, id, "from another");
        other.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetId", &()).unwrap();
        press(&service, id, "default");
        assert_eq!(pressed.recv_timeout(SOON).unwrap(), "default");
    }

    #[test]
    fn without_a_service_it_says_so() {
        let Some(bus) = PrivateBus::start() else { return };
        let desktop = Desktop::start(Some(bus.address.clone()), SOON);
        assert!(desktop.answers().is_err());
        assert!(desktop.deliver(Toast::default()).is_err());
        // it starts later (the desktop was still loading): no restart of PLA is needed
        let (_service, _shown) = service(&bus, Duration::ZERO);
        assert_eq!(desktop.answers(), Ok(()));
        assert_eq!(desktop.deliver(Toast::default()), Ok(()));
    }

    #[test]
    fn a_service_that_hangs_holds_nobody_up() {
        let Some(bus) = PrivateBus::start() else { return };
        let (_service, _shown) = service(&bus, Duration::from_secs(3));
        let desktop = Desktop::start(Some(bus.address.clone()), Duration::from_millis(300));
        let started = Instant::now();
        desktop.show(Toast::default());
        assert!(started.elapsed() < Duration::from_millis(100), "the scheduler goes on");
        assert!(desktop.deliver(Toast::default()).is_err());
        assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    }

    #[test]
    fn a_missing_service_is_logged_once_until_it_is_back() {
        let mut talker = Talker::new(None, SOON, channel().0);
        let failed = Err("no service".to_owned());
        let logged: Vec<bool> = [&failed, &failed, &Ok(()), &failed].into_iter().map(|a| talker.starts_failing(a)).collect();
        assert_eq!(logged, [true, false, false, true]);
    }

    #[test]
    fn a_test_never_reaches_the_users_desktop() {
        assert!(desktop().answers().unwrap_err().contains("test"));
    }
}
