# TeXeed GPUI

Windows x64 开发版需要 Rust stable（MSVC）、Visual Studio C++ 生成工具、Windows SDK 和 PowerShell 7。安装 TeX Live 并将其 bin 目录加入 PATH。

在仓库根目录执行以下命令。

```powershell
./scripts/install-pdfium.ps1
cargo build --locked
cargo run --locked
```

也可以用 `cargo run --locked -- C:\work\main.tex` 打开文档。
