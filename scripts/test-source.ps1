param([switch]$BuildOnly,[switch]$SkipBuild,[switch]$LightTheme)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$root=Split-Path $PSScriptRoot
Push-Location $root
try {
    if(!$SkipBuild){
        # Avoid changing system-wide modifier keys or taking focus from the user's apps.
        $folder=Join-Path $root ('artifacts/probes/'+[guid]::NewGuid().ToString('N'))
        New-Item $folder -ItemType Directory | Out-Null
        Copy-Item Cargo.toml,Cargo.lock,windows,prompts $folder -Recurse
        foreach($name in 'Cargo.toml','Cargo.lock'){
            $path=Join-Path $folder $name
            (Get-Content $path -Raw).Replace('name = "texeed-gpui"','name = "texeed-source-test"')|Set-Content $path -NoNewline
        }
        Copy-Item "$PSScriptRoot/grid-probe.rs" "$folder/windows/src/markdown/grid/clipboard.rs" -Force
        $path=Join-Path $folder 'windows/src/main.rs'
        $code=Get-Content $path -Raw
        $key='    fn run(&mut self, cmd: Cmd, w: &mut Window, cx: &mut Context<Self>) {'
        if($code.Split($key).Length -ne 2){throw 'Could not find command dispatcher'}
        $code.Replace($key,$key+'if cmd==Cmd::Build && std::path::Path::new("answers-test").is_file(){std::fs::write("answers-build","unexpected").unwrap();}')|Set-Content $path -NoNewline
        # Hold a real compile before input scanning so that a preview click
        # and a close operation can be checked at the same stage on fast PCs.
        $path=Join-Path $folder 'windows/src/typeset.rs'
        $code=Get-Content $path -Raw
        $key='let mut inputs = latex::Inputs::scan(&root, &path, &source);'
        if($code.Split($key).Length -ne 2){throw 'Could not locate typeset worker'}
        $hold='for _ in 0..300 {if !std::path::Path::new("hold-preview").exists(){break}std::thread::sleep(std::time::Duration::from_millis(50));}'
        $code.Replace($key,($hold+$key))|Set-Content $path -NoNewline
        Add-Content "$folder/windows/src/markdown/view.rs" (Get-Content "$PSScriptRoot/block-probe.rs" -Raw)
        $path=Join-Path $folder 'windows/src/menu.rs'
        $code=Get-Content $path -Raw
        $key='        let k = event.keystroke.key.as_str();'
        if($code.Split($key).Length -ne 2){throw 'Could not locate keyboard dispatch'}
        $bridge=Get-Content "$PSScriptRoot/source-probe.rs" -Raw
        $code.Replace($key,($key+[Environment]::NewLine+$bridge))|Set-Content $path -NoNewline
        # Substitute only the file dialog and hold worker reads at known boundaries.
        $path=Join-Path $folder 'windows/src/ai/attachments.rs'
        $code=Get-Content $path -Raw
        $picker='let chosen = match kind {'
        $read='for handle in chosen {'
        if($code.Split($picker).Length -ne 2 -or $code.Split($read).Length -ne 2){throw 'Could not locate file picker'}
        $end=$code.IndexOf('.unwrap_or_default()', $code.IndexOf($picker))
        $code=$code.Insert($end,'}').Replace($picker,'let chosen = if let Ok(s)=std::fs::read_to_string("form-upload-test"){let name=s.trim(); if name=="cancel"{None}else{Some(vec![rfd::FileHandle::from(std::env::current_dir().unwrap().join(name))])}}else{ match kind {')
        $code=$code.Replace($read,$read+'if std::path::Path::new("form-upload-test").is_file(){for _ in 0..500 {if !handle.path().with_extension("hold").exists(){break}std::thread::sleep(std::time::Duration::from_millis(40));}}')
        ($code+[Environment]::NewLine+(Get-Content "$PSScriptRoot/upload-probe.rs" -Raw))|Set-Content $path -NoNewline
        $path=Join-Path $folder 'windows/src/ai/paste.rs'
        $code=Get-Content $path -Raw
        $key='cx.read_from_clipboard()'
        if($code.Split($key).Length -ne 2){throw 'Could not locate paste dispatch'}
        $bridge=Get-Content "$PSScriptRoot/paste-probe.rs" -Raw
        $code.Replace($key,('({'+$bridge+'})'))|Set-Content $path -NoNewline
        $path=Join-Path $folder 'windows/src/ai/profiles.rs'
        $code=Get-Content $path -Raw
        $key='cx.open_url(url.as_str());'
        if($code.Split($key).Length -ne 2){throw 'Could not locate browser handoff'}
        # Record the local redirect only. This isolated copy cannot launch a browser.
        $bridge=Get-Content "$PSScriptRoot/login-probe.rs" -Raw
        $code.Replace($key,$bridge)|Set-Content $path -NoNewline
        $features=if($env:TEXEED_GPUI_CAPTURE -eq 'd3d'){@('--features','window-capture')}
        cargo build --locked @features --manifest-path "$folder/Cargo.toml" --target-dir "$root/target"
        (Get-FileHash "$root/target/debug/texeed-source-test.exe" -Algorithm SHA256).Hash|Set-Content "$root/target/debug/texeed-source-test.login"
    }
    if($BuildOnly){return}
    & "$PSScriptRoot/test-window.ps1" -Scene unlock -Probe uploads -WaitMs 1900 -LightTheme:$LightTheme
    foreach($variant in 'welcome','tex','md'){
        & "$PSScriptRoot/test-window.ps1" -Scene menumap -Probe $variant -WaitMs 2000 -LightTheme:$LightTheme
    }
    & "$PSScriptRoot/test-window.ps1" -Scene mention -WaitMs 1800 -Probe keys -LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene reading -Probe find -WaitMs 1900 -LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene alt -WaitMs 1800 -Probe keys
    & "$PSScriptRoot/test-window.ps1" -Scene login -WaitMs 1800 -Probe keys -LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene host -Probe stop -WaitMs 1800 -LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene host -Probe undo -WaitMs 1800 -LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene paste -WaitMs 1800
    & "$PSScriptRoot/test-window.ps1" -Scene paste -WaitMs 1800 -LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene paste -WaitMs 1800 -Probe photo -LightTheme:$LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene revise -WaitMs 1800 -LightTheme -Probe keys
    foreach($light in $false,$true){
        & "$PSScriptRoot/test-window.ps1" -Scene revise -WaitMs 1750 -Probe rows -LightTheme:$light
        & "$PSScriptRoot/test-window.ps1" -Scene revise -WaitMs 1750 -Probe arrows -LightTheme:$light
        & "$PSScriptRoot/test-window.ps1" -Scene revise -WaitMs 1750 -Probe objects -LightTheme:$light
        & "$PSScriptRoot/test-window.ps1" -Scene revise -WaitMs 1750 -Probe empty -LightTheme:$light
    }
    & "$PSScriptRoot/test-window.ps1" -Scene notes -WaitMs 1800 -LightTheme -Probe keys
    & "$PSScriptRoot/test-window.ps1" -Scene marks -WaitMs 1800 -LightTheme -Probe keys
    & "$PSScriptRoot/test-window.ps1" -Scene links -WaitMs 5500
    & "$PSScriptRoot/test-window.ps1" -Scene links -WaitMs 5500 -LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene media -WaitMs 5500 -LightTheme -Probe keys
    & "$PSScriptRoot/test-window.ps1" -Scene priority -WaitMs 1800 -LightTheme -Probe keys
    & "$PSScriptRoot/test-window.ps1" -Scene batch -WaitMs 1800 -LightTheme:$LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene batch -WaitMs 1800 -Probe mixed -LightTheme:$LightTheme
    foreach($theme in $false,$true){
        foreach($area in 'emoji','emoji-md'){
            & "$PSScriptRoot/test-window.ps1" -Scene caret -WaitMs 3800 -Probe $area -LightTheme:$theme
        }
        & "$PSScriptRoot/test-window.ps1" -Scene marks -Probe emoji -WaitMs 2500 -LightTheme:$theme
    }
    & "$PSScriptRoot/test-window.ps1" -Scene reload -WaitMs 1800 -LightTheme:$LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene command -WaitMs 1800 -LightTheme:$LightTheme
    foreach($entry in 'tex','md'){
        & "$PSScriptRoot/test-window.ps1" -Scene source -WaitMs 1450 -Probe $entry -LightTheme:$LightTheme
    }
    & "$PSScriptRoot/test-window.ps1" -Scene multi -WaitMs 1900 -Probe keys -LightTheme:$LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene multi -WaitMs 1900 -Probe edge
    & "$PSScriptRoot/test-window.ps1" -Scene ai -WaitMs 5500 -Probe answers
    & "$PSScriptRoot/test-window.ps1" -Scene unlock -WaitMs 1700 -Probe keys -LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene exports -WaitMs 5500 -Probe keys
    & "$PSScriptRoot/test-window.ps1" -Scene replace -WaitMs 2600 -Probe keys -LightTheme:$LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene sharedinput -WaitMs 3900 -Probe target -LightTheme:$LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene popupkeys -WaitMs 2900 -Probe keys -LightTheme:$LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene tabbar -WaitMs 2400 -Probe keys -LightTheme:$LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene mixpaste -WaitMs 2400 -Probe keys -LightTheme:$LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene flow -WaitMs 2400 -Probe keys
    & "$PSScriptRoot/test-window.ps1" -Scene flow -WaitMs 2100 -Probe exit -LightTheme:$LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene flow -WaitMs 2400 -Probe listquote -LightTheme:$LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene flow -WaitMs 2400 -Probe listblocks -LightTheme:$LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene flow -WaitMs 2400 -Probe listlayout -LightTheme:$LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene gaps -WaitMs 5500 -Probe keys
    & "$PSScriptRoot/test-window.ps1" -Scene prose -WaitMs 1800 -Probe keys
    & "$PSScriptRoot/test-window.ps1" -Scene ink -WaitMs 1800 -Probe keys
    & "$PSScriptRoot/test-window.ps1" -Scene ink -WaitMs 1800 -Probe keys -LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene manual -WaitMs 1800 -Probe keys
    & "$PSScriptRoot/test-window.ps1" -Scene edges -WaitMs 1800 -Probe keys
    & "$PSScriptRoot/test-window.ps1" -Scene fences -WaitMs 1800 -Probe keys
    & "$PSScriptRoot/test-window.ps1" -Scene fences -WaitMs 1800 -Probe keys -LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene cells -WaitMs 1800 -Probe keys -LightTheme
    foreach($light in $false,$true){
        & "$PSScriptRoot/test-window.ps1" -Scene emphasis -WaitMs 2200 -LightTheme:$light
        & "$PSScriptRoot/test-window.ps1" -Scene spanselect -WaitMs 1850 -LightTheme:$light
    }
    & "$PSScriptRoot/test-window.ps1" -Scene table -WaitMs 1450 -LightTheme:$LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene table -Probe grid -WaitMs 1450 -LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene code -WaitMs 1450 -LightTheme:$LightTheme
    foreach($mode in 'chapter','replaced',0,1,2,3){
        & "$PSScriptRoot/test-window.ps1" -Scene follow -Probe "$mode" -WaitMs 5500 -LightTheme:$LightTheme
    }
    & "$PSScriptRoot/test-window.ps1" -Scene print -WaitMs 5500 -Probe keys -LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene crop -WaitMs 5500 -LightTheme:$LightTheme
    foreach($theme in $false,$true){
        & "$PSScriptRoot/test-window.ps1" -Scene invert -WaitMs 4200 -LightTheme:$theme
    }
    & "$PSScriptRoot/test-window.ps1" -Scene zoom -WaitMs 5500 -LightTheme:$LightTheme
    & "$PSScriptRoot/test-window.ps1" -Scene sync -WaitMs 5500 -Probe keys -LightTheme:$LightTheme
}finally{Pop-Location}
