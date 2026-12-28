// Inject only in the temporary keyboard test executable.
if k == "f12" {
    let state = self.current().unwrap().editor.read(cx);
    let sample = serde_json::json!({"text":state.value().to_string(),"cursor":state.cursor(),"selection":state.selected_range()});
    std::fs::write("source.json",sample.to_string()).unwrap();
    cx.stop_propagation();
    return;
}
if let Some(shortcut) = match k {
    "f5"=>Some("ctrl-z"), "f6"=>Some("ctrl-y"), "f7"=>Some("ctrl-/"),
    "f8"=>Some("ctrl-shift-f"), "f9"=>Some("ctrl-a"), "f10"=>Some("ctrl-s"), _=>None
}{
    w.defer(cx,move |w,cx|{w.dispatch_keystroke(Keystroke::parse(shortcut).unwrap(),cx);});
    cx.stop_propagation();
    return;
}
