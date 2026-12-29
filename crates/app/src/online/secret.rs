//! A password's way back in an arena: a code the server tells once, asked for
//! when an account is made (or later, with the password), and the door's page
//! that takes it for a new password.

use super::*;

/// The page of the code, and the door's form that uses one.
#[derive(Default)]
pub(super) struct Secret {
    /// Typed: username, code, password.
    user: String,
    typed: String,
    pass: String,
    /// The code the server gave, to be written down.
    code: Option<String>,
    error: String,
    /// An account just made (or got back): into the arena afterwards.
    connect: Option<String>,
    /// The session on its way comes from a code.
    pub back: bool,
}

/// What a server says about an account, in the player's language; anything
/// else stays as it came.
pub(super) fn server_words(e: &str) -> String {
    let e = e.to_uppercase();
    if let Some(n) = e.strip_prefix("TOO MANY ATTEMPTS: TRY AGAIN IN ") {
        return tf("arena.w_wait", &[("n", &n.trim_end_matches(" S"))]);
    }
    match e.as_str() {
        "WRONG USERNAME OR PASSWORD" => t("arena.w_login").into(),
        "WRONG USERNAME OR CODE" => t("arena.w_code").into(),
        "WRONG PASSWORD" => t("arena.w_password").into(),
        "USERNAME TAKEN" => t("arena.w_taken").into(),
        _ => e,
    }
}

impl OnlineScreen {
    fn clear_secret(&mut self) {
        self.secret = Secret::default();
        for id in ["rec_user", "rec_code", "rec_pass", "sec_pass"] {
            self.ui.set_input(id, "");
        }
    }

    /// The server at `i` gives codes.
    pub(super) fn has_codes(&self, i: usize) -> bool {
        self.servers.get(i).is_some_and(|r| r.recovery)
    }

    /// The door's page for a forgotten password.
    pub(super) fn open_forgot(&mut self) {
        self.clear_form();
        self.clear_secret();
        self.forgot = true;
        if self.has_codes(self.acct_server) {
            self.refresh();
            self.ui.edit("rec_user");
        } else {
            self.ui.set_focus(Some("door_back"));
        }
    }

    /// From the arena: a (new) code, for whoever knows the password.
    pub(super) fn open_secret(&mut self) {
        if !self.has_codes(self.sel) {
            self.notice(t("arena.no_codes"), t("arena.no_cards_body"));
            return;
        }
        self.clear_secret();
        self.state = State::Secret;
        self.refresh();
        self.ui.edit("sec_pass");
    }

    /// An account was made with `pass`: its code before anything else. False:
    /// this server has none.
    pub(super) fn first_code(&mut self, addr: &str, key: &str, pass: String) -> bool {
        let row = self.servers.iter().position(|r| r.addr == addr);
        if !row.is_some_and(|i| self.is_arena(i) && self.has_codes(i)) || pass.is_empty() {
            return false;
        }
        self.clear_secret();
        self.secret.connect = Some(addr.into());
        self.state = State::Secret;
        self.ask_code(OnlineClient::new(addr, Some(key.into())), pass);
        true
    }

    fn ask_code(&mut self, c: OnlineClient, pass: String) {
        if self.jobs.iter().any(|j| matches!(j, Job::Code(_))) {
            return;
        }
        self.secret.error.clear();
        self.jobs
            .push(Job::Code(Pending::spawn(move || c.recovery_code(&pass))));
    }

    pub(super) fn code_read(&mut self, r: OnlineResult<String>) {
        match r {
            Ok(code) => {
                self.secret.code = Some(code);
                self.pending_focus_key = Some("sec_copy".into());
                if let Some(p) = self.progress.as_mut() {
                    p.recovery = true;
                }
            }
            // the account is there all the same; the arena offers a code
            Err(e) if self.secret.connect.is_some() => {
                log::warn!("online: recovery code: {e}");
                self.secret_done();
            }
            Err(rugen_net::online::OnlineError::Server(e)) => self.secret.error = server_words(&e),
            Err(e) => {
                log::warn!("online: recovery code: {e}");
                self.secret.error = t("profile.cannot_reach_the_server").into();
            }
        }
        self.secret.pass.clear();
        self.ui.set_input("sec_pass", "");
    }

    /// Off the page: into the arena.
    pub(super) fn secret_done(&mut self) {
        let connect = self.secret.connect.take();
        self.clear_secret();
        match connect {
            Some(addr) => self.enter_after(&addr),
            None => {
                self.state = State::Arena;
                self.pending_focus_key = Some("arena_ranked".into());
            }
        }
    }

    pub(super) fn secret_action(&mut self, what: &str) {
        let (kind, v) = what.split_once(':').unwrap_or((what, ""));
        let short = |n: usize| v.chars().take(n).collect::<String>();
        match kind {
            "user" => self.secret.user = short(rugen_proto::account::USERNAME_MAX),
            "code" => self.secret.typed = short(40),
            "pass" => self.secret.pass = short(rugen_proto::account::PASSWORD_MAX),
            "next_user" => self.ui.edit("rec_code"),
            "next_code" => self.ui.edit("rec_pass"),
            "make" => {
                let pass = self.secret.pass.clone();
                if !pass.is_empty() {
                    self.ask_code(self.client.clone(), pass);
                }
            }
            "copy" => {
                let code = self.secret.code.clone().unwrap_or_default();
                if crate::clipboard::copy(&code) {
                    self.notice(t("arena.code_copied"), t("arena.code_copied_body"));
                } else {
                    self.clipboard = false;
                }
            }
            "done" => self.secret_done(),
            "recover" => self.recover(),
            _ => {}
        }
    }

    fn recover(&mut self) {
        let s = &self.secret;
        let (user, code, pass) = (s.user.trim().to_string(), s.typed.clone(), s.pass.clone());
        if user.is_empty() || code.trim().is_empty() || pass.is_empty() {
            self.secret.error = t("arena.fill_all").into();
            return;
        }
        if let Some(e) = form_error(AcctForm::Create, &user, &pass, "", &pass) {
            self.secret.error = e.into();
            return;
        }
        if self.jobs.iter().any(|j| matches!(j, Job::Session(..))) {
            return;
        }
        let addr = self.acct_addr();
        if self.identity(&addr) != Identity::Fine {
            self.dialog = self.identity_dialog(&addr);
            return;
        }
        self.secret.error.clear();
        self.secret.back = true;
        // (a new code replaces the one used up)
        self.acct_pass.clone_from(&pass);
        let mut c = OnlineClient::new(&addr, None);
        let job = Pending::spawn(move || c.recover(&user, &code, &pass));
        self.jobs.push(Job::Session(addr, AcctForm::Login, job));
    }

    /// The code was not taken (`e`), or no answer came.
    pub(super) fn recover_failed(&mut self, e: Option<&str>) {
        self.secret.back = false;
        self.acct_pass.clear();
        self.secret.error = match e {
            Some(e) => server_words(e),
            None => t("profile.cannot_reach_the_server").into(),
        };
    }

    pub(super) fn secret_json(&self) -> Value {
        let s = &self.secret;
        let busy = self
            .jobs
            .iter()
            .any(|j| matches!(j, Job::Code(_) | Job::Session(..)));
        json!({
            "code": s.code,
            "ask": s.code.is_none() && s.connect.is_none(),
            "wait": s.code.is_none() && s.connect.is_some(),
            "has": self.progress.as_ref().is_some_and(|p| p.recovery),
            "error": s.error,
            "busy": busy,
            "idle": !busy,
            "copy": self.clipboard,
            "color": self.row_color(self.sel).unwrap_or(arena::PLAIN),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_server_says_is_translated_when_known() {
        assert_eq!(server_words("wrong password"), t("arena.w_password"));
        assert!(server_words("TOO MANY ATTEMPTS: TRY AGAIN IN 30 S").contains("30"));
        assert_eq!(server_words("server full"), "SERVER FULL");
    }
}
