// Inject only in the temporary keyboard test executable.
if k == "f2" {
    w.defer(cx,|w,cx|{
        let position = w.mouse_position();
        let modifiers=Modifiers{control:true,..Default::default()};
        let button=MouseButton::Left;
        w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent{position,modifiers,button,click_count:1,first_mouse:false}),cx);
        w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent{position,modifiers,button,click_count:1}),cx);
    });
    cx.stop_propagation();
    return;
}
if k == "f12" {
    let state = self.current().unwrap().editor.read(cx);
    let sample = serde_json::json!({"text":state.value().to_string(),"cursor":state.cursor(),"selection":state.selected_range()});
    std::fs::write("source.json",sample.to_string()).unwrap();
    cx.stop_propagation();
    return;
}
if let Some(shortcut) = match k {
    "f3"=>Some("ctrl-j"),
    "f5"=>Some("ctrl-z"), "f6"=>Some("ctrl-y"), "f7"=>Some("ctrl-/"),
    "f8"=>Some("ctrl-shift-f"), "f9"=>Some("ctrl-a"), "f10"=>Some("ctrl-s"), _=>None
}{
    w.defer(cx,move |w,cx|{w.dispatch_keystroke(Keystroke::parse(shortcut).unwrap(),cx);});
    cx.stop_propagation();
    return;
}
