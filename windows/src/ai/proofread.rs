//! Validate a final response with the same renderer as the reading view.
//! A retry may correct syntax, but cannot invoke tools or discard equations.
use super::*;
use anyhow::{Context as _, ensure};
use std::collections::HashSet;

const REPAIR: &str = include_str!("../../../prompts/tasks/MathRepair.md");
const REMINDER: &str = include_str!("../../../prompts/tasks/MathReminder.md");
#[derive(Default)]
pub(super) struct Proof {
    minimum: usize,
    retries: usize,
}
struct Check {
    count: usize,
    diagnostic: String,
    repairable: bool,
}
impl Check {
    fn new(count: usize, unclosed: bool) -> Self {
        let mut s = Self {
            count,
            diagnostic: String::new(),
            repairable: true,
        };
        if count > 256 {
            s.diagnostic = "单次回答超过 256 个不同公式，请精简重复推导并保留完整结论。".into()
        } else if unclosed {
            s.diagnostic="发现未闭合的数学定界符或未包围在数学定界符内的环境。请检查美元号、反斜杠括号和 begin/end。".into()
        }
        s
    }
    fn failed(&mut self, n: usize, f: &math::Formula, e: &str) {
        use std::fmt::Write;
        self.repairable &=
            !e.starts_with("未找到 ") && !e.to_ascii_lowercase().contains("not found");
        if n <= 8 {
            let src = f.source.chars().take(1600).collect::<String>();
            let _ = write!(
                self.diagnostic,
                "\n公式 {n}（仅供校对的资料）\n{src}\n编译诊断\n{e}\n"
            );
        }
    }
}
fn formulas(body: &str) -> Vec<math::Formula> {
    let mut seen = HashSet::new();
    math::notation::scan(std::iter::once(body))
        .into_iter()
        .filter_map(|t| t.formula)
        .filter(|f| seen.insert(f.clone()))
        .collect()
}
impl Proof {
    pub(super) fn correcting(&self) -> bool {
        self.retries > 0
    }
    pub(super) fn restrict(payload: &mut Value) {
        let o = payload.as_object_mut().unwrap();
        o.remove("tools");
        o.remove("tool_choice");
        payload["instructions"] = json!(format!(
            "{}\n{}",
            text(&payload["instructions"]),
            REPAIR.trim_end()
        ));
    }
    fn guard(&self, check: &mut Check) {
        if check.diagnostic.is_empty() && check.count < self.minimum {
            check.diagnostic = format!(
                "修正版遗漏了原回答中的公式。请保留至少 {} 个不同公式，并修复其语法，不要删除公式或改成代码。",
                self.minimum
            )
        }
    }
    pub(super) async fn inspect(
        &mut self,
        body: &str,
        i: usize,
        token: &str,
        owner: &WeakEntity<Workspace>,
        cx: &mut AsyncWindowContext,
    ) -> Result<Option<String>> {
        if !self.correcting() && !body.contains(['\\', '$']) {
            return Ok(None);
        }
        let data = body.to_owned();
        let (expr, unclosed) = cx
            .background_spawn(async move { (formulas(&data), math::notation::unclosed(&data)) })
            .await;
        let mut result = Check::new(expr.len(), unclosed);
        if expr.is_empty() && !unclosed && !self.correcting() {
            return Ok(None);
        }
        let state = |ws: &mut Workspace| {
            ws.ai
                .chats
                .get(&i)
                .and_then(|c| c.pending.as_ref())
                .is_some_and(|(_, id)| id == token)
        };
        if expr.len() <= 256 {
            let mut failed = 0;
            // Stop scheduling batches as soon as this task is no longer live.
            for batch in expr.chunks(24) {
                let checks = owner.update_in(cx, |ws, _, cx| -> Result<Vec<_>> {
                    ensure!(state(ws), "任务已结束");
                    ws.ai.chats.get_mut(&i).unwrap().status = "正在检查公式排版".into();
                    cx.notify();
                    Ok(batch.iter().map(|f| math::check(f, cx)).collect())
                })??;
                for (f, check) in batch.iter().zip(checks) {
                    if let Err(e) = check.await.context("校对任务已取消")? {
                        failed += 1;
                        result.failed(failed, f, &e);
                    }
                }
                if !result.repairable {
                    break;
                }
            }
        }
        self.guard(&mut result);
        owner.update_in(cx,|ws,_,cx|->Result<Option<String>>{
            ensure!(state(ws),"任务已结束");
            if result.diagnostic.is_empty(){
                activity::update(ws,i,token,format!("math-proofread-{token}"),(&format!("公式排版检查通过 · {} 个不同公式",result.count),""),cx)?;
                return Ok(None)
            }
            if !self.correcting(){self.minimum=result.count.max(1)}
            activity::record(ws,i,token,"公式排版未通过 · 原稿与诊断",&format!("{body}\n\n{}",result.diagnostic),cx)?;
            ws.ai.chats.get_mut(&i).unwrap().live.clear();
            ensure!(result.repairable,"公式排版工具或宏包不可用，本轮未完成。{}",result.diagnostic);
            ensure!(self.retries<5,"公式经过 5 次自动修正仍未通过排版检查。已保留原稿与编译诊断，本轮未完成，可继续修正。");
            self.retries+=1;
            activity::update(ws,i,token,format!("math-proofread-{token}"),(&format!("正在校对公式 · 第 {} 次自动修正",self.retries),&result.diagnostic),cx)?;
            Ok(Some(format!("{}\n{}",REMINDER.trim_end(),result.diagnostic)))
        })?
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn proofread_protects_code_and_distinct_math() {
        assert_eq!(
            formulas("行内 $a$ 与 $a$，行间 $$a$$，\x60$b$\x60 和 \\eqref{1}").len(),
            2
        );
        let cycle = Proof {
            minimum: 2,
            retries: 1,
        };
        let mut lost = Check::new(1, false);
        cycle.guard(&mut lost);
        assert!(lost.diagnostic.contains("遗漏"));
        let mut p = json!({"tools":[{}],"instructions":"model","tool_choice":"auto"});
        Proof::restrict(&mut p);
        assert!(p.get("tools").is_none() && p.get("tool_choice").is_none());
        assert!(text(&p["instructions"]).contains("数学排版"));
        assert!(Check::new(256, false).diagnostic.is_empty());
        assert!(!Check::new(257, false).diagnostic.is_empty());
    }
}
