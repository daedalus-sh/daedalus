//! What a visitor reads when there is no app to show: a page with the reason
//! for a person, one line and the number for a program.

use std::io::{self, Write};

use super::http::Head;

/// Why a visit does not get to an app.
#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    /// What was sent is not a request, or could be read in two ways.
    Garbled,
    /// Another account of this computer, or a program that is not the person's.
    Stranger,
    /// Another page asked for more than to open it.
    Page,
    /// No app has this name.
    NoApp(String),
    /// More than one computer has an app of this name: each address, and the
    /// computer it is on.
    Which(String, Vec<(String, String)>),
    /// It does not run now, and why, in a sentence.
    Off { app: String, why: String },
    /// It runs and does not answer.
    Silent(String),
    /// The computer it is on does not answer.
    Asleep { app: String, computer: String },
    /// The home, which knows the way, is not reached.
    NoHome(String),
    /// As many visits as there can be.
    Full,
}

impl Why {
    pub fn number(&self) -> u16 {
        match self {
            Why::Garbled => 400,
            Why::Stranger | Why::Page => 403,
            Why::NoApp(_) => 404,
            Why::Which(..) => 300,
            _ => 503,
        }
    }

    /// The title, and the sentence under it.
    pub fn words(&self) -> (String, String) {
        let (title, text) = match self {
            Why::Garbled => ("This was not understood".into(), "Open the app again.".into()),
            Why::Stranger => (
                "This app is private".into(),
                "Only the person who set up Daedalus on this computer can open it here.".into(),
            ),
            Why::Page => (
                "Another website asked for this".into(),
                "Daedalus did not let it. Open the app from Daedalus, or type its address.".into(),
            ),
            Why::NoApp(name) => (
                format!("There is no app called {name}"),
                "It was removed, or never installed in your home.".into(),
            ),
            Why::Which(name, _) => (
                format!("Which {name}?"),
                "More than one of your computers has it.".into(),
            ),
            Why::Off { app, why } => (format!("{app} is not running"), why.clone()),
            Why::Silent(app) => (
                format!("{app} does not answer"),
                "It runs, and may still be starting. This page tries again by itself.".into(),
            ),
            Why::Asleep { app, computer } => (
                format!("{computer} is off or asleep"),
                format!("{app} is on it. Wake it, and this page opens the app by itself."),
            ),
            Why::NoHome(app) => (
                "Your home does not answer".into(),
                format!("{app} is on another of your computers, and your home knows the way. This page tries again by itself."),
            ),
            Why::Full => (
                "Too many visits at once".into(),
                "Close a few pages of the app, and open it again.".into(),
            ),
        };
        (title, text)
    }

    /// Whether to look again may change it.
    fn passes(&self) -> bool {
        matches!(
            self,
            Why::Off { .. } | Why::Silent(_) | Why::Asleep { .. } | Why::NoHome(_) | Why::Full
        )
    }

    pub fn send(&self, person: bool, to: &mut impl Write) -> io::Result<()> {
        let number = self.number();
        let said = match number {
            300 => "Multiple Choices",
            400 => "Bad Request",
            403 => "Forbidden",
            404 => "Not Found",
            _ => "Service Unavailable",
        };
        let (kind, text) = match person {
            true => ("text/html; charset=utf-8", self.html()),
            false => {
                let (title, text) = self.words();
                ("text/plain; charset=utf-8", format!("{title}. {text}\n"))
            }
        };
        let again = if self.passes() {
            "Retry-After: 5\r\n"
        } else {
            ""
        };
        write!(
            to,
            "HTTP/1.1 {number} {said}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n{again}\
             Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\
             Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'\r\n\
             Connection: close\r\n\r\n{text}",
            text.len(),
        )
    }

    fn html(&self) -> String {
        let (title, text) = self.words();
        let mut list = String::new();
        if let Why::Which(_, all) = self {
            for (address, computer) in all {
                list.push_str(&format!(
                    "<li><a href=\"{}\">{}</a></li>",
                    escaped(address),
                    escaped(computer)
                ));
            }
            list = format!("<ul>{list}</ul>");
        }
        let again = match self.passes() {
            true => "<meta http-equiv=\"refresh\" content=\"5\">",
            false => "",
        };
        format!(
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
             <meta name=\"viewport\" content=\"width=device-width\">{again}\
             <title>{title}</title><style>{STYLE}</style></head>\
             <body><main><h1>{title}</h1><p>{text}</p>{list}</main></body></html>",
            title = escaped(&title),
            text = escaped(&text),
        )
    }
}

const STYLE: &str = include_str!("page.css");

/// Whether a person reads the answer: a page opened, not a part of one.
pub fn person(head: &Head) -> bool {
    let opens = matches!(head.first[0].as_str(), "GET" | "HEAD");
    opens
        && match head.one("sec-fetch-dest") {
            Some(for_) => for_ == "document",
            None => (head.one("accept")).is_some_and(|a| a.contains("text/html")),
        }
}

fn escaped(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}
