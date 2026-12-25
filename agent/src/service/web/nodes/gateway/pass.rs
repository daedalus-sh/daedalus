//! One request for an outside model, through LiteLLM, whose answer is passed
//! on as it comes (nodes/answers.rs). Sent once, never repeated.
use super::Http;
use crate::controller::models::Outside;
use std::time::Duration;

impl Http {
    /// Err: why there is no answer, as words after "The outside service".
    pub(in crate::service::web) fn pass(
        &self,
        ask: &str,
        kind: &str,
        body: Vec<u8>,
        silence: Duration,
    ) -> Result<Outside, String> {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(self.timeout)
            .timeout_read(silence)
            .timeout_write(self.timeout)
            .redirects(0)
            .build();
        let asked = agent
            .post(&format!("{}/v1/{ask}", self.base))
            .set("Authorization", &format!("Bearer {}", self.key))
            .set("Content-Type", kind)
            .set("Accept-Encoding", "identity")
            .send_bytes(&body);
        let got = match asked {
            Ok(got) | Err(ureq::Error::Status(_, got)) => got,
            // The error's own text may hold the address.
            Err(_) => return Err("did not answer".into()),
        };
        Ok(Outside {
            number: got.status(),
            kind: got.header("content-type").unwrap_or_default().into(),
            body: Box::new(got.into_reader()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use tiny_http::{Response, Server};

    #[test]
    fn it_is_sent_once_and_its_refusal_is_an_answer() {
        let server = Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr());
        let gateway = Http::new(base, "word".into(), Duration::from_secs(2));
        for status in [200, 429] {
            let got = std::thread::scope(|s| {
                s.spawn(|| {
                    let asked = server
                        .recv_timeout(Duration::from_secs(3))
                        .unwrap()
                        .unwrap();
                    assert_eq!(asked.url(), "/v1/chat/completions");
                    let word = asked
                        .headers()
                        .iter()
                        .find(|h| h.field.equiv("Authorization"));
                    assert_eq!(word.unwrap().value.as_str(), "Bearer word");
                    asked
                        .respond(Response::from_string("said").with_status_code(status))
                        .unwrap();
                });
                let limit = Duration::from_secs(2);
                gateway.pass("chat/completions", "application/json", b"{}".into(), limit)
            })
            .unwrap();
            let mut text = String::new();
            let mut body = got.body;
            body.read_to_string(&mut text).unwrap();
            assert_eq!((got.number, text.as_str()), (status, "said"));
            assert!(server.try_recv().unwrap().is_none());
        }
        drop(server);
        let limit = Duration::from_secs(1);
        let gone = gateway.pass("completions", "application/json", vec![], limit);
        assert_eq!(gone.err().unwrap(), "did not answer");
    }
}
