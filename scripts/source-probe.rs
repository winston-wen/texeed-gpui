// Inject only in the temporary keyboard test executable.
if matches!(k,"f1"|"f2") && std::path::Path::new("exit-list-test").is_file(){
    if k=="f1" {
        let v:serde_json::Value=serde_json::from_slice(&std::fs::read("exit-list-test").unwrap()).unwrap();
        let start=v["start"].as_str().unwrap();
        let body=format!("{}{}",start,v["tail"].as_str().unwrap());
        self.current().unwrap().editor.update(cx,|e,cx|{
            e.focus(w,cx);
            e.replace_all(body,w,cx);
            e.set_selected_range(start.len()..start.len(),cx);
        });
    }else{
        assert_eq!(std::env::var("TEXEED_GPUI_TEST_BACKGROUND").as_deref(),Ok("1"));
        assert!(std::env::var_os("TEXEED_GPUI_HOME").is_some());
        cx.write_to_clipboard(ClipboardItem::new_string("甲\r\n乙".into()));
        w.defer(cx,move|w,cx|{w.dispatch_keystroke(Keystroke::parse("ctrl-v").unwrap(),cx);});
    }
    cx.stop_propagation();
    return
}
if matches!(k,"f1"|"f2"|"f3"|"f4"|"f5"|"f6"|"f7"|"f8"|"f12") && std::path::Path::new("form-upload-test").is_file(){
    self.upload_probe(k,w,cx);
    cx.stop_propagation();return
}
if matches!(k,"f1"|"f2"|"f3"|"f4"|"f8") && std::path::Path::new("emphasis-test").is_file(){
    match k{
        "f4"=>{
            let [a,b]:[usize;2]=serde_json::from_slice(&std::fs::read("range.json").unwrap()).unwrap();
            self.current().unwrap().editor.update(cx,|e,cx|{e.focus(w,cx);e.set_selected_range(a..b,cx)});
        }
        "f8"=>self.key(&KeyDownEvent{keystroke:Keystroke::parse("ctrl-b").unwrap(),is_held:true,prefer_character_input:false},w,cx),
        _=>{
            let key=match k{"f1"=>"ctrl-b","f2"=>"ctrl-i",_=>"ctrl-u"};
            w.defer(cx,move|w,cx|{w.dispatch_keystroke(Keystroke::parse(key).unwrap(),cx);});
        }
    }
    cx.stop_propagation();return
}
if matches!(k,"f1"|"f2"|"f3"|"f4"|"f5"|"f6"|"f12") && std::path::Path::new("menu-test").is_file() {
    match k {
        "f1"|"f2" => {
            if let Some(tab)=self.editor_tab(){
                tab.editor.update(cx,|e,cx|e.set_readonly(k=="f1",cx));
            }
        }
        "f3"|"f4"|"f5"|"f6"=>{
            let binding=match k {"f3"=>"ctrl-/","f4"=>"alt-z","f5"=>"ctrl-enter",_=>"ctrl-b"};
            w.defer(cx,move|w,cx|{w.dispatch_keystroke(Keystroke::parse(binding).unwrap(),cx);});
        }
        _=>{
            let rows=|p| self.rows(p,w.is_fullscreen(),cx).into_iter().map(|r|{
                serde_json::json!({"title":r.label,"shortcut":r.key,"enabled":r.enabled,"checked":r.checked,
                    "action":r.cmd.map(|cmd|format!("{cmd:?}"))})
            }).collect::<Vec<_>>();
            let detail=serde_json::json!({
                "titles":TITLES,
                "groups":(0..TITLES.len()).map(|n|rows(Panel::Group(n))).collect::<Vec<_>>(),
                "recent":rows(Panel::Recent),
                "themes":rows(Panel::Themes),
                "other":rows(Panel::Chats)
            });
            std::fs::write("menu.json",serde_json::to_string_pretty(&detail).unwrap()).unwrap();
        }
    }
    cx.stop_propagation();return
}
if std::path::Path::new("invert-test").is_file() && matches!(k,"f1"|"f2"|"f3"|"f4"|"f12"){
    match k {
        "f1"=>w.defer(cx,|w,cx|{w.dispatch_keystroke(Keystroke::parse("ctrl-i").unwrap(),cx);}),
        "f2"=>self.key(&KeyDownEvent{keystroke:Keystroke::parse("ctrl-i").unwrap(),is_held:true,prefer_character_input:false},w,cx),
        // Simulate a different compile target without changing keyboard focus.
        "f3"=>{let other=self.tabs.iter().position(|t|t.name()=="other.tex").unwrap();self.project.active_entry=Some(other);self.active=other;},
        "f4"=>self.run(Cmd::Theme(None),w,cx),
        _=>{
            let states=self.tabs.iter().filter(|t|t.is_entry()).map(|t|{
                let p=&t.pages;
                serde_json::json!({"file":t.name(),"inverted":p.temporary_inversion,"page":p.current,
                    "offset":[f32::from(p.scroll.offset().x),f32::from(p.scroll.offset().y)],"zoom":p.zoom.manual})
            }).collect::<Vec<_>>();
            std::fs::write("invert.json",serde_json::json!({"focused":self.focused_pdf(w,cx).map(|i|self.tabs[i].name()),"active":self.current().map(|t|t.name()),"papers":states}).to_string()).unwrap();
        }
    }
    cx.stop_propagation();return
}
if matches!(k,"f1"|"f2"|"f4"|"f8"|"f12") && std::path::Path::new("sharedinput-test").is_file() {
    let root=&self.project.root;
    let cmd=match k{
        "f8"=>Cmd::Entry(root.join("second.tex")),
        "f4"=>Cmd::File(root.join("shared.md")),
        "f1"=>Cmd::File(root.join("notes.md")),
        "f2"=>Cmd::File(root.join("piece.tex")),
        "f12"=>{
            let entries=self.tabs.iter().filter(|t|t.is_entry()).map(|t|{
                let inputs=t.inputs.as_ref().unwrap();
                serde_json::json!({"name":t.name(),"export":crate::export::label(t.export_version()),"md":inputs.contains(&root.join("shared.md")),"tex":inputs.contains(&root.join("piece.tex")),"revision":t.revision,"pdf":t.pdf.as_ref().map(|p|p.revision),"generation":t.pdf.as_ref().map(|p|p.generation),"failed":t.failed})
            }).collect::<Vec<_>>();
            let open=(0..2).map(|i|self.layout.owner(crate::dock::Key::Preview(i)).is_some()).collect::<Vec<_>>();
            let sample=serde_json::json!({"open":open,"focused":self.layout.focused,"target":self.entry_for(self.active),"current":self.tabs[self.active].name(),"active":self.project.active_entry,"building":self.building.is_some(),"dirty":self.tabs[self.active].dirty,"entries":entries,"previewStatus":self.preview_status(),"status":self.message});
            std::fs::write("shared.json",sample.to_string()).unwrap();
            cx.stop_propagation();return
        }
        _=>unreachable!()
    };
    self.run(cmd,w,cx);cx.stop_propagation();return
}
if std::path::Path::new("tabbar-test").is_file(){
    if k=="f8"{
        let dir=self.current().unwrap().doc.path.parent().unwrap().to_path_buf();
        for n in 1..=10{self.run(Cmd::File(dir.join(format!("chapter-{n:02}-measurement.md"))),w,cx)}
        cx.stop_propagation();return
    }
    if k=="f12"{
        let (_,g)=self.layout.owner(self.layout.focused.unwrap()).unwrap();
        let h=&g.strip;
        let items=g.keys.iter().enumerate().map(|(idx,&key)|{
            let b=h.bounds_for_item(idx).unwrap();
            serde_json::json!({"name":format!("{key:?}"),"x":f32::from(b.left()+h.offset().x),"end":f32::from(b.right()+h.offset().x),"active":key==g.active})
        }).collect::<Vec<_>>();
        let record=serde_json::json!({"x":f32::from(h.bounds().left()),"end":f32::from(h.bounds().right()),"offset":f32::from(-h.offset().x),"max":f32::from(h.max_offset().x),"arrows":h.arrows(),"items":items,"drag":self.gesture.is_some()});
        std::fs::write("tabs.json",record.to_string()).unwrap();
        cx.stop_propagation();return
    }
    if matches!(k,"f5"|"f6"){
        let shortcut=if k=="f5"{"ctrl-tab"}else{"ctrl-shift-tab"};
        w.defer(cx,move |w,cx|{w.dispatch_keystroke(Keystroke::parse(shortcut).unwrap(),cx);});
        cx.stop_propagation();return
    }
}
if matches!(k,"f8"|"f4") && (std::path::Path::new("flow-test").is_file() || std::path::Path::new("form-test").is_file()){
    let key=if k=="f8"{"shift-enter"}else{"shift-tab"};
    w.defer(cx,move|w,cx|{w.dispatch_keystroke(Keystroke::parse(key).unwrap(),cx);});
    cx.stop_propagation();
    return
}
if matches!(k,"f8"|"f4"|"f2") && std::path::Path::new("prose-test").is_file(){
    let key=match k {"f8"=>"ctrl-k","f4"=>"shift-left",_=>"shift-right"};
    w.defer(cx,move|w,cx|{w.dispatch_keystroke(Keystroke::parse(key).unwrap(),cx);});
    cx.stop_propagation();
    return
}
if k=="f8" && std::path::Path::new("find-test").is_file(){
    w.defer(cx,move|w,cx|{
        w.dispatch_keystroke(Keystroke::parse("ctrl-f").unwrap(),cx);
    });
    cx.stop_propagation();
    return
}
if matches!(k,"f1"|"f2"|"f3") && std::path::Path::new("alt-test").is_file(){
    let chord=k=="f2";
    let access=k=="f3";
    w.defer(cx,move|w,cx|{
        let alt=Modifiers{alt:true,..Default::default()};
        let mut send=|modifiers| {
            w.dispatch_event(PlatformInput::ModifiersChanged(ModifiersChangedEvent{
                modifiers,capslock:Default::default()
            }),cx);
        };
        send(alt);
        if chord {
            send(Modifiers{shift:true,..alt});
            send(alt);
        }
        if access {
            w.dispatch_keystroke(Keystroke::parse("alt-v").unwrap(),cx);
        }
        w.dispatch_event(PlatformInput::ModifiersChanged(ModifiersChangedEvent{
            modifiers:Default::default(),capslock:Default::default()
        }),cx);
    });
    cx.stop_propagation();
    return
}
if matches!(k,"f1"|"f2"|"f3") && std::path::Path::new("paste-test").is_file(){
    std::fs::write("paste-test",k).unwrap();
    w.defer(cx,move|w,cx|{w.dispatch_keystroke(Keystroke::parse("ctrl-v").unwrap(),cx);});
    cx.stop_propagation();return
}
if k=="f3" && self.project.root.join("media.md").is_file(){
    let bytes=std::fs::read(self.project.root.join("logo.png")).unwrap();
    let item=ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png,bytes));
    self.paste_markdown_picture(&item,w,cx);
    cx.stop_propagation();
    return
}
if k=="f8" && ["notes-test","mixed-test"].iter().any(|p|std::path::Path::new(p).is_file()){
    w.defer(cx,move|w,cx|{
        w.dispatch_keystroke(Keystroke::parse("ctrl-enter").unwrap(),cx);
    });
    cx.stop_propagation();
    return
}
if k=="f8" && std::path::Path::new("marks-test").is_file(){
    w.defer(cx,move|w,cx|{
        w.dispatch_keystroke(Keystroke::parse("ctrl-g").unwrap(),cx);
    });
    cx.stop_propagation();
    return
}
if k=="f2" && std::path::Path::new("print-test").is_file(){
    w.defer(cx,move|w,cx|{
        w.dispatch_keystroke(Keystroke::parse("ctrl-p").unwrap(),cx);
    });
    cx.stop_propagation();
    return
}
if k=="f8" && (std::path::Path::new("follow-test").is_file()||std::path::Path::new("code-test").is_file()){
    w.defer(cx,move|w,cx|{
        let position=w.mouse_position();
        let delta=ScrollDelta::Lines(point(0.,if std::path::Path::new("code-test").is_file(){-24.}else{-125.}));
        w.dispatch_event(PlatformInput::Scroll(ScrollEvent{position,delta,..Default::default()}),cx);
    });
    cx.stop_propagation();
    return
}
if matches!(k,"f1"|"f2"|"f3"|"f4"|"f8"|"f11"|"f13"|"f14") && std::path::Path::new("table-test").is_file(){
    let shortcut=match k{"f1"=>"ctrl-enter","f2"=>"alt-right","f3"=>"ctrl-t","f4"=>"shift-tab","f8"=>"alt-down","f13"=>"ctrl-f","f14"=>"ctrl-h",_=>"ctrl-shift-backspace"};
    w.defer(cx,move |w,cx|{w.dispatch_keystroke(Keystroke::parse(shortcut).unwrap(),cx);});
    cx.stop_propagation();
    return
}
if matches!(k,"f13"|"f14"|"f15"|"f16"|"f17") && std::path::Path::new("cells-test").is_file(){
    let shortcut=match k {"f13"=>"shift-up","f14"=>"shift-down","f15"=>"ctrl-shift-left","f16"=>"ctrl-shift-right",_=>"ctrl-x"};
    w.defer(cx,move |w,cx|{w.dispatch_keystroke(Keystroke::parse(shortcut).unwrap(),cx);});
    cx.stop_propagation();
    return
}
if matches!(k,"f1"|"f2"|"f3"|"f4"|"f8"|"f11") && std::path::Path::new("cells-test").is_file(){
    if k=="f3"||k=="f8"{
        if self.current().is_some_and(|t|t.editing_cell()) {
            let key=Keystroke::parse(if k=="f3"{"ctrl-c"}else{"ctrl-v"}).unwrap();
            self.markdown_key(&key,w,cx);
        }
        cx.stop_propagation();
        return
    }
    let shortcut=match k{"f1"=>"ctrl-b","f2"=>"shift-right","f4"=>"shift-left",_=>"shift-enter"};
    w.defer(cx,move |w,cx|{w.dispatch_keystroke(Keystroke::parse(shortcut).unwrap(),cx);});
    cx.stop_propagation();
    return
}
if k=="f1" || k=="f4" && !std::path::Path::new("multi-test").is_file() {
    let dy=if k=="f1"{1.}else{-1.};
    w.defer(cx,move|w,cx|{
        let position=w.mouse_position();
        let modifiers=Modifiers{control:true,..Default::default()};
        let delta=ScrollDelta::Lines(point(0.,dy));
        w.dispatch_event(PlatformInput::Scroll(ScrollEvent{position,delta,modifiers,..Default::default()}),cx);
    });
    cx.stop_propagation();
    return
}
if k=="f11"{
    let t=&self.tabs[0];
    let pdf=t.pdf.as_ref().unwrap();
    let screen=w.mouse_position();
    let hit=t.hit(screen);
    let b=t.pages.paper_bounds(0,&pdf.pages).unwrap();
    let offset=t.pages.scroll.offset();
    let sample=serde_json::json!({"page":hit.map(|p|p.page),"x":hit.map(|p|p.at.x),"y":hit.map(|p|p.at.y),
        "bands":pdf.pages[0].crop().bands.len(),"inset":pdf.pages[0].crop().left,"height":f32::from(b.size.height),"current":t.pages.current,"line":t.editor.read(cx).cursor_position().line,"source_y":t.editor.read(cx).scroll_y_f64(),"pdf_focus":t.pages.focus.is_focused(w),"pdf_y":f32::from(offset.y),"width":f32::from(b.size.width),"left":f32::from(b.left()+offset.x),"top":f32::from(b.top()+offset.y),"scale":t.pages.zoom.manual});
    if std::path::Path::new("follow-test").is_file() && let Some(center)=t.hit(t.pages.scroll.bounds().center()){
        let target=format!("{}:{:.4}:{:.4}:{}",center.page+1,center.at.x,center.at.y,pdf.file.display());
        std::fs::write("center.txt",target).unwrap();
    }
    std::fs::write("page.json",sample.to_string()).unwrap();
    cx.stop_propagation();
    return
}
if k == "f2" {
    w.defer(cx,|w,cx|{
        let position = w.mouse_position();
        let modifiers=if std::path::Path::new("multi-test").is_file(){Modifiers::alt()}else{Modifiers::control()};
        let button=MouseButton::Left;
        w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent{position,modifiers,button,click_count:1,first_mouse:false}),cx);
        w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent{position,modifiers,button,click_count:1}),cx);
    });
    cx.stop_propagation();
    return;
}
if k=="f12"&&std::path::Path::new("drop-test").is_file(){
    let root=self.project.root.clone();
    let paths=if root.join("media.md").is_file(){
        ExternalPaths([root.join("示意 图.svg"),root.join("logo.png")].into_iter().collect())
    }else{ExternalPaths([root.join("note.md"),root.join("note.md"),root.join("main.tex"),root.join(".texeed"),root.parent().unwrap().join("outside.md")].into_iter().collect())};
    w.defer(cx,move|w,cx|{
        let position=w.mouse_position();
        for event in [FileDropEvent::Entered{position,paths},FileDropEvent::Pending{position}]{
            w.dispatch_event(PlatformInput::FileDrop(event),cx);
        }
    });
    cx.stop_propagation();
    return
}
if matches!(k,"f8"|"f12") && std::path::Path::new("answers-test").is_file(){
    if k=="f8"{
        w.defer(cx,move|w,cx|{w.dispatch_keystroke(Keystroke::parse("ctrl-enter").unwrap(),cx);});
    }else{
        let chat=self.ai.focused_chat(w,cx);
        let sample=serde_json::json!({"focus":chat,"composer":chat.is_some_and(|i|self.ai.composer_focused(i,w,cx)),"building":self.building.is_some(),"pdf":self.tabs.iter().filter_map(|t|t.pdf.as_ref().map(|p|p.generation)).collect::<Vec<_>>()});
        std::fs::write("answers.json",sample.to_string()).unwrap()
    }
    cx.stop_propagation();
    return
}
if k=="f12" && std::path::Path::new("exports-test").is_file(){
    let labels=self.nav.panel.map(|panel|self.rows(panel,w.is_fullscreen(),cx).into_iter().map(|r|(r.label,r.enabled)).collect::<Vec<_>>());
    let sample=serde_json::json!({"panel": format!("{:?}",self.nav.panel),"labels":labels,"active":self.nav.row,"entries":self.tabs.iter().map(|t|(t.doc.path.display().to_string(),t.is_entry(),t.failed,t.pdf.is_some())).collect::<Vec<_>>()});
    std::fs::write("exports.json",sample.to_string()).unwrap();
    cx.stop_propagation();
    return
}
if std::path::Path::new("replace-test").is_file(){
    if k=="f8" {
        w.defer(cx,move|w,cx|{w.dispatch_keystroke(Keystroke::parse("ctrl-h").unwrap(),cx);});
        return;
    }
}
if k == "f12" {
    let state = self.current().unwrap().editor.read(cx);
    let caret=self.current().unwrap().markdown.as_ref().and_then(|p| p.geometry()).and_then(|g| g.caret.get()).map(|b| [f32::from(b.left()),f32::from(b.top())]);
    let points=if std::path::Path::new("multi-test").is_file(){
        (0..state.text().len().min(120)).filter_map(|o|state.range_to_bounds(&(o..o)).map(|b|[f32::from(b.left()),f32::from(b.center().y)])).collect::<Vec<_>>()
    }else{vec![]};
    let mut sample = serde_json::json!({"caret":caret,"readonly":state.presentation().is_readonly(),"dirty":self.current().unwrap().dirty,"status":self.message,"text":state.value().to_string(),"cursor":state.cursor(),"selection":state.selected_range(),"menu":state.completion_menu_state().open,"labels":state.completion_menu_state().items.iter().map(|x|&x.label).collect::<Vec<_>>()});
    if std::path::Path::new("follow-test").is_file(){
        sample["file"]=serde_json::json!(self.current().unwrap().doc.path.file_name().unwrap().to_string_lossy());
        sample["row"]=serde_json::json!(state.cursor_position().line);
        sample["source_y"]=serde_json::json!(state.scroll_y_f64());
        sample["visible"]=serde_json::json!(state.visible_row_range());
        sample["tabs"]=serde_json::json!(self.tabs.len());
    }
    if std::path::Path::new("multi-test").is_file(){
        sample["visible"]=serde_json::json!(state.visible_row_range());
        sample["points"]=serde_json::json!(points);
        sample["ranges"]=serde_json::json!(state.selections());
        sample["multi"]=serde_json::json!(self.current().unwrap().sequence.multiple());
        sample["row"]=serde_json::json!(state.cursor_position().line);
    }
    if std::path::Path::new("replace-test").is_file(){
        let session=state.search_session();
        sample["search"]=serde_json::json!({"focused":state.focus_handle(cx).is_focused(w),"open":session.is_active(),"query":session.query,"regex":session.is_regex(),"result":session.replacement_result,"matches":session.matcher.len()});
    }
    if std::path::Path::new("emphasis-test").is_file(){
        sample["sidebar"]=self.sidebar.into();
        sample["instant"]=self.current().unwrap().instant().into();
        sample["cell"]=self.current().unwrap().editing_cell().into();
    }
    if std::path::Path::new("exit-list-test").is_file(){
        sample["cell"]=self.current().unwrap().editing_cell().into();
        sample["focused"]=state.focus_handle(cx).is_focused(w).into();
        sample["page_focused"]=self.current().unwrap().markdown.as_ref().unwrap().focused.into();
        if std::path::Path::new("list-block-layout").is_file()
            && let Some(g)=self.current().unwrap().markdown.as_ref().unwrap().geometry(){
            sample["layout"]=g.list_block_layout();
        }
        std::fs::write("source.pending",sample.to_string()).unwrap();
        std::fs::rename("source.pending","source.json").unwrap();
    }else{
        std::fs::write("source.json",sample.to_string()).unwrap();
    }
    cx.stop_propagation();
    return;
}
if let Some(shortcut) = match k {
    "f3" if std::path::Path::new("multi-test").is_file()=>Some("ctrl-c"),
    "f4" if std::path::Path::new("multi-test").is_file()=>Some("ctrl-x"),
    "f8" if std::path::Path::new("multi-test").is_file() || std::path::Path::new("mixpaste-test").is_file()=>Some("ctrl-v"),
    "f3"=>Some("ctrl-j"),
    "f8" if std::path::Path::new("emoji-test").is_file()=>Some("shift-right"),
    "f8" if std::path::Path::new("popupkeys-test").is_file()=>Some("shift-f10"),
    "f8" if std::path::Path::new("command-test").is_file()=>Some("ctrl-space"),
    "f5" if std::path::Path::new("follow-test").is_file()=>Some("ctrl-home"),
    "f6" if std::path::Path::new("follow-test").is_file()=>Some("ctrl-end"),
    "f5"=>Some("ctrl-z"), "f6"=>Some("ctrl-y"), "f7"=>Some("ctrl-/"),
    "f8"=>Some("ctrl-shift-f"), "f9"=>Some("ctrl-a"), "f10"=>Some("ctrl-s"), _=>None
}{
    w.defer(cx,move |w,cx|{w.dispatch_keystroke(Keystroke::parse(shortcut).unwrap(),cx);});
    cx.stop_propagation();
    return;
}
