//! What the host asks and tells its user, in words: the same on Linux (a notification, linux_pairing.rs) and Windows (a
//! dialog, windows_dialog.rs).

#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub title: String,
    pub body: String,
    /// the button that agrees; none: there is nothing to ask, only to show
    pub yes: Option<String>,
    pub no: String,
}

/// The name comes from the network, before the iPad is trusted: no lines of its own, not endless.
pub fn one_line(name: &str) -> String {
    name.chars().map(|c| if c.is_control() { ' ' } else { c }).take(40).collect()
}

/// ask: a new iPad, which this computer's user has to let in; otherwise only the code. The code is in the title,
/// which is never cut or folded away.
pub fn pairing(peer: &str, code: &str, ask: bool, ru: bool) -> Question {
    let t = |en: &str, r: &str| if ru { r.to_string() } else { en.to_string() };
    let peer = one_line(peer);
    let body = match (ask, ru) {
        (true, false) => format!("Type it in on “{peer}”, then press Pair. If the device did not ask for the code, press Cancel and forget this computer on it."),
        (true, true) => format!("Введите его на «{peer}», затем нажмите «Сопрячь». Если устройство не спросило код, нажмите «Отмена» и забудьте на нём этот компьютер."),
        (false, false) => format!("Type it in on “{peer}”: it does not know this computer yet."),
        (false, true) => format!("Введите его на «{peer}»: это устройство ещё не знает этот компьютер."),
    };
    Question { title: t("Pairing code: ", "Код сопряжения: ") + code, body, yes: ask.then(|| t("Pair", "Сопрячь")), no: if ask { t("Cancel", "Отмена") } else { t("Close", "Закрыть") } }
}

pub fn forgetting(name: &str, ru: bool) -> Question {
    let (name, t) = (one_line(name), |en: &str, r: &str| if ru { r.to_string() } else { en.to_string() });
    Question {
        title: if ru { format!("Забыть «{name}»?") } else { format!("Forget “{name}”?") },
        body: t(
            "Connecting over Wi-Fi will need pairing again: forget this computer on the device too, so that it asks for the code. The cable needs no pairing.",
            "Для подключения по Wi-Fi потребуется повторное сопряжение: забудьте этот компьютер и на устройстве, чтобы оно спросило код. По кабелю сопряжение не нужно.",
        ),
        yes: Some(t("Forget", "Забыть")),
        no: t("Cancel", "Отмена"),
    }
}

/// One device, called so, or all of them.
pub fn disconnecting(name: Option<&str>, ru: bool) -> Question {
    let t = |en: &str, r: &str| if ru { r.to_string() } else { en.to_string() };
    let (title, body) = match name.map(one_line) {
        Some(n) => (
            t(&format!("Disconnect “{n}”?"), &format!("Отключить «{n}»?")),
            t(
                "It will not come back by itself: connect it again from this menu or from the device.",
                "Само устройство не вернётся: подключить его снова можно из этого меню или с самого устройства.",
            ),
        ),
        None => (
            t("Disconnect all devices?", "Отключить все устройства?"),
            t(
                "They will not come back by themselves: connect them again from this menu or from the devices.",
                "Сами они не вернутся: подключить их снова можно из этого меню или с самих устройств.",
            ),
        ),
    };
    Question { title, body, yes: Some(t("Disconnect", "Отключить")), no: t("Cancel", "Отмена") }
}

/// What asking for updates brought: `new` is the release that is out; answered: GitHub did.
pub fn update(new: Option<&str>, answered: bool, ru: bool) -> Question {
    let t = |en: &str, r: &str| if ru { r.to_string() } else { en.to_string() };
    let ours = env!("CARGO_PKG_VERSION");
    let title = match new {
        Some(v) => t(&format!("Version {v} is out"), &format!("Вышла версия {v}")),
        None if answered => t("You have the latest version", "У вас последняя версия"),
        None => t("Could not check for updates", "Не удалось проверить обновления"),
    };
    let body = if new.is_some() || answered {
        t(&format!("This is ShowMyScreen {ours}."), &format!("Сейчас стоит ShowMyScreen {ours}."))
    } else {
        t("GitHub did not answer. Try again later.", "GitHub не ответил. Попробуйте позже.")
    };
    Question { title, body, yes: new.map(|_| t("Open Page", "Открыть страницу")), no: if new.is_some() { t("Later", "Позже") } else { "OK".into() } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_about_updates_has_a_page_only_with_a_release() {
        let q = update(Some("9.9.9"), true, true);
        assert_eq!((q.title.as_str(), q.yes.as_deref(), q.no.as_str()), ("Вышла версия 9.9.9", Some("Открыть страницу"), "Позже"));
        assert!(q.body.contains(env!("CARGO_PKG_VERSION")));
        let (same, none) = (update(None, true, false), update(None, false, false));
        assert_eq!((same.title.as_str(), same.yes, same.no.as_str()), ("You have the latest version", None, "OK"));
        assert_eq!((none.title.as_str(), none.yes), ("Could not check for updates", None));
    }

    #[test]
    fn disconnecting_names_the_device_or_all() {
        assert_eq!(disconnecting(Some("Tom\n"), false).title, "Disconnect “Tom ”?");
        assert_eq!(disconnecting(None, true).title, "Отключить все устройства?");
    }

    #[test]
    fn a_question_has_the_code_in_its_title_and_two_buttons() {
        let q = pairing("iPad", "012 345", true, false);
        assert_eq!((q.title.as_str(), q.yes.as_deref(), q.no.as_str()), ("Pairing code: 012 345", Some("Pair"), "Cancel"));
        assert!(q.body.contains("“iPad”"));
        let ru = pairing("iPad", "012 345", true, true);
        assert_eq!((ru.title.as_str(), ru.yes.as_deref()), ("Код сопряжения: 012 345", Some("Сопрячь")));
    }

    #[test]
    fn a_code_alone_asks_nothing() {
        assert_eq!(pairing("iPad", "012 345", false, false).yes, None);
        assert!(pairing("iPad", "012 345", false, true).title.contains("012 345"));
    }

    #[test]
    fn forgetting_names_the_ipad() {
        let q = forgetting("Tom & Co\n", false);
        assert_eq!((q.title.as_str(), q.yes.as_deref()), ("Forget “Tom & Co ”?", Some("Forget")));
        let ru = forgetting("iPad", true);
        assert_eq!((ru.title.as_str(), ru.yes.as_deref()), ("Забыть «iPad»?", Some("Забыть")));
    }

    #[test]
    fn a_name_from_the_network_brings_no_lines_and_ends() {
        assert_eq!(one_line("Tom\r\nPair"), "Tom  Pair");
        assert_eq!(one_line(&"й".repeat(500)).chars().count(), 40);
    }
}
