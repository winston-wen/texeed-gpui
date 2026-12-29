//! Translate an entire CF_HTML selection before making one undoable edit.
use super::*;
use edit::{Edit, change};
use flow::Item;
use parse::Fragment;
mod parse;

impl Workspace {
    pub(super) fn paste_rich(
        &mut self,
        data: &mut Option<ClipboardItem>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if grid::has_table()
            || data.as_ref().is_some_and(|item| {
                item.entries()
                    .iter()
                    .any(|e| matches!(e, ClipboardEntry::ExternalPaths(_)))
            })
        {
            return false;
        }
        let Some(t) = self.current() else {
            return false;
        };
        let e = t.editor.read(cx);
        let Some(page) = t
            .markdown
            .as_ref()
            .filter(|p| p.instant && p.cell.is_none())
        else {
            return false;
        };
        let selection = e.selected_range();
        if !e.is_editable()
            || e.is_composing()
            || !e.focus_handle(cx).is_focused(w)
            || !picture::allows(&page.doc, &page.text, &selection)
        {
            return false;
        }
        let Some(raw) = grid::html_fragment(w) else {
            return false;
        };
        let plain = data.as_ref().and_then(|x| x.text());
        if let Some(text) = plain.as_ref()
            && data.as_ref().is_some_and(|i| i.entries().len() > 1)
        {
            // Preserve the text fallback for a web selection with a bitmap preview.
            *data = Some(ClipboardItem::new_string(text.clone()));
        }
        let op = match parse::parse(&raw, plain.is_some()) {
            Ok(Some(content)) => content.insert(&page.text, selection),
            Err(()) if plain.is_none() => {
                self.message = "无法完整粘贴这段图文。请分开复制文字和图片。".into();
                cx.notify();
                return true;
            }
            _ => return false,
        };
        let Some(op) = op else { return false };
        t.sequence.stop(&t.editor, cx);
        edit::edit(&t.editor, op, w, cx);
        cx.notify();
        true
    }
}
fn code_at(body: &str) -> usize {
    body.bytes()
        .take_while(|b| matches!(b, b'\x60' | b'~'))
        .count()
}
fn prefix_lines(body: &str, prefix: &str) -> Option<String> {
    if prefix.len().saturating_mul(body.matches('\n').count()) > 4_000_000 {
        return None;
    }
    Some(body.replace('\n', &format!("\n{prefix}")))
}
impl Fragment {
    fn insert(&self, s: &str, range: Range<usize>) -> Option<Edit> {
        let first = self.parts.first()?;
        let last = self.parts.last()?;
        let only = self.parts.len() == 1;
        let mut value = self
            .parts
            .iter()
            .map(|p| p.body.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        if !self.web && self.parts.iter().all(|p| p.code.is_none()) {
            return Some(change(range, value));
        }
        let mut selection = range;
        let start = s[..selection.start].rfind('\n').map_or(0, |i| i + 1);
        let end = selection.end
            + s[selection.end..]
                .find('\n')
                .unwrap_or(s.len() - selection.end);
        let mut lines = s[start..end].split('\n');
        let line = lines.next()?;
        let last_line = lines.next_back();
        let structured = |line: &str| {
            paragraph::quoted(line).0 > 0
                || Item::parse(line).is_some()
                || block::HEADER.is_match(line)
        };
        if self.web && (structured(line) || last_line.is_some_and(structured)) {
            return None;
        }
        let (_, body) = paragraph::quoted(line);
        let quote = &line[..line.len() - body.len()];
        let quote = if selection.start == start { "" } else { quote };
        let right = selection.end < end;
        let item = Item::parse(body);
        let heading = block::HEADER.find(body).map_or(0, |m| m.end());
        let from = start + quote.len() + item.as_ref().map_or(0, |it| it.width);
        if selection.start < from && selection.start != start {
            return None;
        }
        let title = if only
            && last_line.is_none()
            && first.tag == "pre"
            && heading != 0
            && selection.start == from + heading
        {
            heading
        } else {
            0
        };
        let left = selection.start > from + title;
        let gap = format!("\n{}\n", quote.trim_end());
        if !self.web
            && only
            && let Some((_, code)) = &first.code
        {
            if left && !code.contains('\n') {
                return Some(change(selection, code));
            }
            if let Some(item) = item
                && last_line.is_none()
                && selection.start >= from
            {
                let marker = if left {
                    edit::next_number(item.marker)
                } else {
                    item.marker.to_owned()
                };
                let indent = " ".repeat(item.indent);
                let open = format!("{quote}{indent}{marker} ");
                let continuation = format!("{quote}{}", " ".repeat(open.len() - quote.len()));
                value = prefix_lines(&value, &continuation)?;
                let mut at = selection.start + code_at(&value);
                if left {
                    at += gap.len() + open.len();
                    value = format!("{gap}{open}{value}")
                } else if right {
                    selection.start = start;
                    value = format!("{open}{value}")
                } else if item.task.is_some() {
                    at += 1 + continuation.len();
                    value = format!("\n{continuation}{value}")
                }
                if right {
                    let tail = if marker.len() > 1 {
                        format!("{indent}{} ", edit::next_number(&marker))
                    } else if left {
                        item.next()
                    } else {
                        body[..item.width].to_string()
                    };
                    value.push_str(&format!("{gap}{quote}{tail}"));
                    at = selection.start + value.len();
                }
                return Some(Edit {
                    at,
                    ..change(selection, value)
                });
            }
        }
        let mut detached = None;
        if left && first.tag.starts_with('h') {
            value.drain(..first.tag.as_bytes()[1] as usize - b'0' as usize + 1);
        } else if left && first.tag == "blockquote" {
            let (head, tail) = first
                .body
                .split_once("\n>\n")
                .map_or((first.body.as_str(), None), |(h, t)| (h, Some(t)));
            let head = head.strip_prefix("> ")?.replace("\n> ", "\n");
            let rest = &value[first.body.len()..];
            if let Some(t) = tail {
                if only {
                    detached = Some(t.to_owned());
                    value = head
                } else {
                    value = format!("{head}\n\n{t}{rest}")
                }
            } else {
                value = format!("{head}{rest}")
            }
        } else {
            value = prefix_lines(&value, quote)?;
            if left && matches!(first.tag.as_str(), "pre" | "list") {
                if only {
                    detached = Some(std::mem::take(&mut value))
                } else {
                    value = format!("{gap}{quote}{value}")
                }
            }
        }
        if let Some(block) = detached {
            let at = selection.start + value.len();
            value.push_str(&s[selection.end..end]);
            value.push_str(&gap);
            value.push_str(quote);
            value.push_str(&block);
            selection.end = end;
            return Some(Edit {
                at,
                ..change(selection, value)
            });
        }
        if title > 0 {
            selection.start -= title
        }
        let before_gap = selection.start + value.len();
        if right && matches!(last.tag.as_str(), "pre" | "list") {
            value += &gap;
            value += quote;
            if title > 0 {
                value += &body[..title]
            }
        }
        let mut op = change(selection, value);
        if right && last.tag == "list" {
            op.at = before_gap;
        } else if !right && last.tag == "pre" && (only || self.web) {
            op.at = op.range.start
                + op.text
                    .len()
                    .saturating_sub(prefix_lines(&last.body, quote)?.len())
                + code_at(&last.body);
        }
        Some(op)
    }
}

#[cfg(test)]
mod tests {
    use super::parse;
    const CODE: &str = "<pre><code class='hljs language-python'><span>def</span> f(x):\n    return x + 1\n</code></pre>";
    const BLOCK: &str = "~~~python\ndef f(x):\n    return x + 1\n~~~";
    fn check(marked: &str, html: &str, expected: &str) {
        let mut source = marked.to_string();
        let start = source.find('|').unwrap();
        source.remove(start);
        let end = source.find('|').unwrap();
        source.remove(end);
        let framed =
            format!("Version:1.0\r\n<html><!--StartFragment-->{html}<!--EndFragment--></html>");
        let op = parse::parse(&framed, true)
            .unwrap()
            .unwrap()
            .insert(&source, start..end)
            .unwrap();
        source.replace_range(op.range, &op.text);
        source.insert(op.at, '|');
        assert_eq!(source, expected.replace('~', "\x60"), "{marked} <- {html}")
    }
    #[test]
    fn listing_context_and_insertion_point() {
        check("甲|换|乙", CODE, &format!("甲|乙\n\n{BLOCK}"));
        check("||甲乙", CODE, &format!("{BLOCK}\n\n|甲乙"));
        check("甲乙||", CODE, &format!("甲乙|\n\n{BLOCK}"));
        check(
            "甲||乙",
            "<pre class='language-c++'>int a;</pre>",
            "甲int a;|乙",
        );
        check(
            "|甲乙|",
            "<pre class='language-c++'>int a;</pre>",
            "~~~|c++\nint a;\n~~~",
        );
        check(
            "甲||乙",
            &format!("<p>头</p>{CODE}<p>尾</p>"),
            &format!("甲头\n\n{BLOCK}\n\n尾|乙"),
        );
        check(
            "甲||乙",
            "<pre class='language-js'>a &lt; b &amp;&amp; <span>b</span> &gt; c<br>\trun();</pre>",
            "甲|乙\n\n~~~js\na < b && b > c\n\trun();\n~~~",
        );
        check(
            "甲||乙",
            "<pre><code class='lang-js'>one</code></pre>\n<pre><code>two</code></pre>",
            "甲|乙\n\n~~~js\none\ntwo\n~~~",
        );
        check(
            "> > 甲||乙",
            CODE,
            &format!("> > 甲|乙\n> >\n> > {}", BLOCK.replace('\n', "\n> > ")),
        );
        check(
            "> - 甲||乙",
            CODE,
            &format!(
                "> - 甲\n>\n> - {}\n>\n> - |乙",
                BLOCK.replace('\n', "\n>   ")
            ),
        );
        check(
            "9. 甲||乙",
            CODE,
            &format!("9. 甲\n\n10. {}\n\n11. |乙", BLOCK.replace('\n', "\n    ")),
        );
        let block = BLOCK.replace('\n', "\n  ");
        check(
            "- [x] 甲||乙",
            CODE,
            &format!("- [x] 甲\n\n- {block}\n\n- [ ] |乙"),
        );
        check("- [x] ||甲", CODE, &format!("- {block}\n\n- [x] |甲"));
        check(
            "- [x] |甲|",
            CODE,
            &format!("- [x] \n  {}", block.replacen("~~~", "~~~|", 1)),
        );
        check(
            "- 甲||",
            CODE,
            &format!("- 甲\n\n- {}", block.replacen("~~~", "~~~|", 1)),
        );
        check("## ||标题", CODE, &format!("{BLOCK}\n\n## |标题"));
        check("## |标题|", CODE, &BLOCK.replacen("~~~", "~~~|", 1));
        check(
            "甲||乙",
            &format!("{CODE}<p>结论</p>"),
            &format!("甲\n\n{BLOCK}\n\n结论|乙"),
        );
        check(
            "甲||乙",
            &format!("<p>示例</p>{CODE}"),
            &format!("甲示例\n\n{BLOCK}\n\n|乙"),
        );
        let raw = "<pre><code>~~~\n\x60\x60\x60</code></pre>";
        assert_eq!(
            parse::parse(raw, true).unwrap().unwrap().parts[0].body,
            "~~~~\n~~~\n\x60\x60\x60\n~~~~"
        );
    }
    #[test]
    fn articles_keep_nested_structure() {
        let quote = "<blockquote><p>引甲</p><p>引乙</p></blockquote>";
        check("甲|换|乙", quote, "甲引甲|乙\n\n> 引乙");
        check("||甲乙", quote, "> 引甲\n>\n> 引乙|甲乙");
        check(
            "甲||",
            "<blockquote>行一<br>行二</blockquote>",
            "甲行一\n行二|",
        );
        check(
            "|甲乙|",
            "<blockquote>外层<blockquote>内部</blockquote>小结</blockquote>",
            "> 外层\n>\n> > 内部\n>\n> 小结|",
        );
        let list = "<ul><li>配置<ol start='3'><li>读</li><li>运行 <code>f()</code></li></ol></li><li>检查</li></ul>";
        let items = "- 配置\n  1. 读\n  2. 运行 ~f()~\n- 检查";
        check("甲|换|乙", list, &format!("甲|乙\n\n{items}"));
        check("||甲乙", list, &format!("{items}|\n\n甲乙"));
        check("|甲乙|", list, &format!("{items}|"));
        check(
            "甲||乙",
            &format!("<p>步骤</p>{list}"),
            &format!("甲步骤\n\n{items}|\n\n乙"),
        );
        check(
            "甲||乙",
            &format!("{list}<p>小结</p>"),
            &format!("甲\n\n{items}\n\n小结|乙"),
        );
        check("甲||乙", "<h3>小节</h3><p>内容</p>", "甲小节\n\n内容|乙");
        check(
            "|甲乙|",
            "<div><h2>小节</h2><blockquote>见 <a href='demo.md'>说明</a></blockquote><ol><li>打开<ul><li>编辑</li></ul></li><li><b>保存</b></li></ol></div>",
            "## 小节\n\n> 见 [说明](demo.md)\n\n1. 打开\n   - 编辑\n2. **保存**|",
        );
        check(
            "|甲乙|",
            "<ul><li><p>一</p><p>二</p></li><li>三</li></ul>",
            "- 一\n\n  二\n\n- 三|",
        );
        check(
            "|甲乙|",
            "<h2>代码</h2><pre>one\n\ntwo</pre>",
            "## 代码\n\n~~~|\none\n\ntwo\n~~~",
        );
    }
    #[test]
    fn mixed_local_images_links_and_fallbacks() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("示例 图.png");
        std::fs::write(&path, include_bytes!("../../../assets/TeXeed.png")).unwrap();
        let uri = url::Url::from_file_path(path).unwrap();
        let img = format!("<img alt='图示' src='{uri}'>");
        let link = format!("![图示]({uri})");
        check(
            "||",
            &format!("<figure>{img}<figcaption>图注</figcaption></figure>"),
            &format!("{link}图注|"),
        );
        check(
            "||",
            &format!(
                "<p>甲 <a href='#参考'>{img}</a> 与 <code>x + y</code>。</p><p>乙<strong>重点</strong><br>见<a href='sub dir/a(1).md#图'>说明</a></p>"
            ),
            &format!(
                "甲 [{link}](#参考) 与 ~x + y~。\n\n乙**重点**\n见[说明](sub%20dir/a%281%29.md#图)|"
            ),
        );
        check(
            "||",
            "<p>按 <a href='#参考'>编号</a> 用 <code>a &#96; b</code></p>",
            "按 [编号](#参考) 用 ~~a ~ b~~|",
        );
        let article = parse::parse("<blockquote>内容</blockquote>", false)
            .unwrap()
            .unwrap();
        for s in ["> 第一行\n内容", "首段\n- 项目", "# 标题", "首段\n> 结尾"] {
            assert!(article.insert(s, 0..s.len()).is_none());
        }
    }
    #[test]
    fn incomplete_or_unsafe_selections_never_insert_a_prefix() {
        for bad in [
            "<pre>open",
            "<pre><code>x</pre>",
            "<pre><img src='file:///bad'></pre>",
            "<pre><script>hidden</script></pre>",
            "<pre> </pre>",
            "<li>游离</li>",
            "<ol>漏项</ol>",
            "<ul><li>截断</ul>",
            "<blockquote><a href='javascript:test'>链接</a></blockquote>",
            "<div><h2>正文</h2><script>hidden</script></div>",
            "<h3>开头</h2>",
            "<b>标题</b><img src='https://example.org/a.jpg'>",
            "<a href='x'><a href='y'>a</a></a>",
            &"<blockquote>".repeat(33),
        ] {
            assert!(parse::parse(bad, true).is_err(), "{bad}");
        }
        assert!(parse::parse("<p>text</p>", true).unwrap().is_none());
        assert!(
            parse::parse("<img src='https://example.org/a.jpg'>", false)
                .unwrap()
                .is_none()
        );
    }
}
