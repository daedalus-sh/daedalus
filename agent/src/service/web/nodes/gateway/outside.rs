//! LiteLLM's half of a source from outside the house: its keys, a row as it
//! was added, and what each app's key may ask for.
use super::Http;
use daedalus_controller_core::litellm::{outside::Outside, rows_of, Row};
use serde_json::{json, Value};

/// The most pages of app keys read, 100 to a page.
const PAGES: usize = 20;

/// Whether `result` is the gateway's own answer `status`, not a failure to
/// reach it.
fn said(result: &Result<Value, String>, status: u16) -> bool {
    let end = format!("gateway returned {status}");
    result.as_ref().is_err_and(|e| e.ends_with(&end))
}

impl Http {
    /// Keep `key` as the credential `name`, new or in place of the one there.
    /// Rows name it, so none of them changes.
    pub(crate) fn keep_credential(&mut self, name: &str, key: &str) -> Result<(), String> {
        let body = json!({
            "credential_name": name,
            "credential_info": {"description": "Set in Daedalus"},
            "credential_values": {"api_key": key},
        });
        if self.credentials()?.iter().any(|n| n == name) {
            let path = format!("/credentials/{name}");
            return self.send("PATCH", &path, Some(&body)).map(drop);
        }
        self.call("/credentials", Some(&body)).map(drop)
    }
}

impl Outside for Http {
    fn row(&mut self, id: &str) -> Result<Option<Row>, String> {
        let answer = self.call(&format!("/model/info?litellm_model_id={id}"), None);
        // It says 400 for an id it does not hold.
        if said(&answer, 400) || said(&answer, 404) {
            return Ok(None);
        }
        let mut rows = rows_of(&answer?);
        Ok(rows.pop().filter(|r| r.id == id))
    }

    fn credentials(&mut self) -> Result<Vec<String>, String> {
        let answer = self.call("/credentials", None)?;
        let list = answer["credentials"]
            .as_array()
            .ok_or("/credentials: an answer without credentials")?;
        let name = |c: &Value| c["credential_name"].as_str().map(str::to_owned);
        Ok(list.iter().filter_map(name).collect())
    }

    fn copy_credential(&mut self, name: &str, id: &str) -> Result<(), String> {
        let body = json!({
            "credential_name": name,
            "credential_info": {"description": "Set in Daedalus"},
            "model_id": id,
        });
        self.call("/credentials", Some(&body)).map(drop)
    }

    fn drop_credential(&mut self, name: &str) -> Result<(), String> {
        let sent = self.send("DELETE", &format!("/credentials/{name}"), None);
        if said(&sent, 404) {
            return Ok(());
        }
        sent.map(drop)
    }

    fn allowed(&mut self) -> Result<Vec<(String, Vec<String>)>, String> {
        let mut out = vec![];
        for page in 1..=PAGES {
            let path = format!("/key/list?return_full_object=true&size=100&page={page}");
            let answer = self.call(&path, None)?;
            let keys = answer["keys"]
                .as_array()
                .ok_or("/key/list: an answer without keys")?;
            for key in keys {
                let name = key["key_alias"].as_str().unwrap_or("a key without a name");
                let models = key["models"].as_array().into_iter().flatten();
                let models: Vec<String> = models
                    .filter_map(|m| m.as_str().map(str::to_owned))
                    .collect();
                out.push((name.to_owned(), models));
            }
            if keys.len() < 100 {
                break;
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tiny_http::{Response, Server};

    /// Every exchange of `act`, answered in turn; what each one asked.
    fn exchanges<T: Send>(
        answers: &[(u16, &str)],
        act: impl FnOnce(&mut Http) -> T + Send,
    ) -> (T, Vec<String>) {
        let server = Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr());
        let mut gateway = Http::new(base, "master".into(), Duration::from_secs(2));
        std::thread::scope(|scope| {
            let client = scope.spawn(move || act(&mut gateway));
            let mut asked = vec![];
            for (status, body) in answers {
                let mut request = server
                    .recv_timeout(Duration::from_secs(3))
                    .unwrap()
                    .unwrap();
                let mut sent = String::new();
                request.as_reader().read_to_string(&mut sent).unwrap();
                asked.push(
                    format!("{} {} {sent}", request.method(), request.url())
                        .trim()
                        .to_owned(),
                );
                let response = Response::from_string(*body).with_status_code(*status);
                request.respond(response).unwrap();
            }
            (client.join().unwrap(), asked)
        })
    }

    #[test]
    fn a_key_is_written_once_and_then_changed_in_place() {
        let none = (200, r#"{"credentials":[]}"#);
        let (done, asked) = exchanges(&[none, (200, "{}")], |g| g.keep_credential("d-x", "s3"));
        done.unwrap();
        assert!(asked[1].starts_with("POST /credentials {"), "{asked:?}");
        assert!(asked[1].contains(r#""credential_values":{"api_key":"s3"}"#));
        let held = (200, r#"{"credentials":[{"credential_name":"d-x"}]}"#);
        let (done, asked) = exchanges(&[held, (200, "{}")], |g| g.keep_credential("d-x", "s4"));
        done.unwrap();
        assert!(asked[1].starts_with("PATCH /credentials/d-x {"));
        // A refusal says the path and the status, never what was sent.
        let (failed, _) = exchanges(&[held, (500, "s5")], |g| g.keep_credential("d-x", "s5"));
        assert_eq!(failed, Err("/credentials/d-x: gateway returned 500".into()));
    }

    #[test]
    fn a_key_goes_once_and_a_copy_names_the_row() {
        let (done, asked) = exchanges(&[(404, "")], |g| g.drop_credential("d-x"));
        done.unwrap();
        assert_eq!(asked, ["DELETE /credentials/d-x"]);
        assert!(exchanges(&[(500, "")], |g| g.drop_credential("d-x"))
            .0
            .is_err());
        let (done, asked) = exchanges(&[(200, "{}")], |g| g.copy_credential("d-x", "row 1"));
        done.unwrap();
        assert!(asked[0].contains(r#""model_id":"row 1""#) && !asked[0].contains("api_key"));
    }

    #[test]
    fn a_row_that_is_not_there_is_none_and_a_gateway_that_fails_is_not() {
        let row = r#"{"data":[{"model_name":"openai/*","litellm_params":{"model":"openai/*"},
            "model_info":{"id":"r1","db_model":true}}]}"#;
        let (found, asked) = exchanges(&[(200, row)], |g| g.row("r1"));
        assert_eq!(found.unwrap().unwrap().model_name, "openai/*");
        assert_eq!(asked, ["GET /model/info?litellm_model_id=r1"]);
        assert_eq!(exchanges(&[(400, "")], |g| g.row("r1")).0, Ok(None));
        assert!(exchanges(&[(500, "")], |g| g.row("r1")).0.is_err());
    }

    #[test]
    fn app_keys_are_read_page_by_page_by_name_and_models_alone() {
        let one = r#"{"token":"hash","key_alias":"news","models":["a"]}"#;
        let full = format!(r#"{{"keys":[{}]}}"#, vec![one; 100].join(","));
        let last = r#"{"keys":[{"token":"hash"}]}"#;
        let (keys, asked) = exchanges(&[(200, &full), (200, last)], |g| g.allowed());
        let keys = keys.unwrap();
        assert_eq!((keys.len(), asked.len()), (101, 2));
        assert_eq!(keys[0], ("news".into(), vec!["a".into()]));
        assert_eq!(keys[100], ("a key without a name".into(), vec![]));
        assert!(!format!("{keys:?}").contains("hash"));
    }
}
