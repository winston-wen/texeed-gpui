# TeXeed 集成

上游 gpui-base 1.2.0，Apache-2.0，来源为 Cargo 的 crates.io 归档，SHA-256 为 96bcda5abf2e0b2489220531f5b7be364809393f5a32f2303facb7fd036c02c2。保留 src、README.md 和 LICENSE-APACHE。Cargo.toml 只保留库目标，使用本地版本标识并禁用发布。更新时对照 src/input/base 下四个文件。

- undo_manager.rs 和 state.rs 提供只读的撤销、重做可用性，包含还未提交的非空输入组。
- state.rs 和 element.rs 为多行练习及主输入预留行号，按实际折行占用空间计算。预留行没有文档位置。只有可编辑控件获得焦点时才画整列底色。
- blink_cursor.rs 将光标调为 3 DIP，输入后亮起的首个周期为 250 ms。应用通过主题设置后续周期。

在仓库根目录运行 scripts/test-windows.ps1 -Windows -Direct3D。caret 场景检查启用条件和行号底色，私有桌面检查亮灭和实际像素宽度，ai 场景验证草稿及多行练习。
