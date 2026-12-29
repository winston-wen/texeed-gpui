// Exercise the real upload path, replacing the OS picker only in a temporary test build.
impl Workspace {
    pub(crate) fn upload_probe(&mut self, k: &str, w: &mut Window, cx: &mut Context<Self>) {
        let book = self.ai.book.as_ref().unwrap();
        let i = (0..book.rows().len()).find(|&j| book.active(j)).unwrap();
        let c = &self.ai.chats[&i];
        let h = book.header(i);
        match k {
            "f1" => self.pick(
                i,
                Some((0, "source".into(), "核对资料".into(), "s1".into())),
                Kind::Upload,
                w,
                cx,
            ),
            "f2" => self.change_queue(i, "", queue::Action::Resume, w, cx),
            "f3" => self.dispatch_queue(i, w, cx),
            "f4" => {
                // Model an already running queue without starting a request on restoration.
                self.ai.book.as_mut().unwrap().edit_header(i)[queue::KEY]["Paused"] = json!(false)
            }
            "f5" | "f6" | "f7" | "f8" => {
                self.ai.chats.get_mut(&i).unwrap().status.clear();
                match k {
                    "f5" => self.submit(i, None, w, cx),
                    "f6" | "f7" => self.change_queue(i, "", queue::Action::Add(k == "f7"), w, cx),
                    _ => self.change_queue(i, "old", queue::Action::Convert, w, cx),
                }
            }
            "f12" => {
                let state = json!({"draft":h["Draft"],"entries":h["Entries"],"queue":h[queue::KEY],"reads":c.reading,
                    "pending":c.form_reads.pending,"status":c.status,"message":self.message,
                    "locked":c.rows[0].form.locked,"turns":c.rows.len()});
                std::fs::write("upload.json", state.to_string()).unwrap();
            }
            _ => unreachable!(),
        }
    }
}
