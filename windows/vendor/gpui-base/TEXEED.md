# TeXeed 集成

上游 gpui-base 1.2.0，Apache-2.0，来源为 Cargo 的 crates.io 归档，SHA-256 为 96bcda5abf2e0b2489220531f5b7be364809393f5a32f2303facb7fd036c02c2。保留 src、README.md 和 LICENSE-APACHE。Cargo.toml 只保留库目标，使用本地版本标识并禁用发布。更新时对照 src/input/base 下四个文件、src/input/editor/search.rs、src/lib.rs、src/scrollbar.rs 和 src/scrollable_mask.rs。

- undo_manager.rs 和 state.rs 提供只读的撤销、重做可用性，包含还未提交的非空输入组。即时 Markdown 给退出列表和软换行的独立编辑记录附上行号、光标位置和可选的父级前缀。撤销、重做时从同一条记录读取，存在尚未提交的内容时暂不读取。丢弃编辑记录同时释放这些数据。
- state.rs 和 element.rs 为多行练习及主输入预留行号，按实际折行占用空间计算。预留行没有文档位置。minimum_editor_rows 调整可见编辑区域下限。主输入框可缩到一行，默认仍有三个行号。只有可编辑控件获得焦点时才画整列底色。
- blink_cursor.rs 将光标调为 3 DIP，输入后亮起的首个周期为 250 ms。应用通过主题设置后续周期。

src/input/editor/search.rs 与应用的查找栏共用 SearchSession，导航和替换使用编辑器真实选区。零宽匹配可以插入文字。fancy-regex 支持有前后文条件的文稿搜索，回溯上限为 100000，求值失败放弃本次匹配。替换前展开全部捕获，按一次操作分组并发出状态，成功后编辑器取回焦点。

src/lib.rs 导出 src/scrollbar.rs 的 ScrollbarActivity。启用后，Always 模式按方向记录偏移变化。两轴共用一次唤醒，最后一次移动后 500 ms 恢复静止色。滑块在轨道横截面的整个宽度可拖。点击空白轨道按一屏滚动，长按使用 Windows 键盘重复延迟与速度，跟随实际滑块位置判断是否继续。

src/scrollable_mask.rs 的 Markdown 横向区域在遮罩旁使用同一 ScrollHandle 绘制细滑块，拖动只改变表格自身的横向位置。普通滚轮仍由外层阅读区接收。unlock -Probe rich 检查高亮、文字选择、表单和相邻宽表。

在仓库根目录运行 scripts/test-windows.ps1 -Windows -Direct3D。caret 场景检查启用条件和行号底色，私有桌面检查亮灭和实际像素宽度，ai 场景验证草稿及多行练习。replace 场景覆盖选区和替换，table 检查即时表格中的查找与替换。pages 的 track 探针核对纵向翻页、长按和拖动，zoom 核对横向拖动与重开。
