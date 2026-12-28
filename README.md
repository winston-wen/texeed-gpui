# TeXeed GPUI

Windows 开发版需要 Rust stable（MSVC）、Visual Studio C++ 生成工具和 Windows SDK。将 TeX Live 的 xelatex 和 pdftocairo 加入 PATH。

在仓库根目录执行以下命令。

```powershell
cargo build --locked
cargo run --locked
```

也可以用 `cargo run --locked -- C:\work\main.tex` 打开文档。
