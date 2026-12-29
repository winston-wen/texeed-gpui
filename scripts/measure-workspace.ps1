param([string]$Base='3a21bc8',[string]$Current,[switch]$Direct3D,[switch]$Reading,[switch]$CompareTypography,[switch]$Markdown,[switch]$Media,[switch]$CodeBlocks,[switch]$FormTable)
$oldCapture=$env:TEXEED_GPUI_CAPTURE
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$root=Split-Path $PSScriptRoot
Push-Location $root
try{
    $features=@()
    if($Direct3D){
        $env:TEXEED_GPUI_CAPTURE='d3d'
        $features=@('--features','window-capture')
    }
    $work=Join-Path $root ("artifacts/probes/"+[Guid]::NewGuid().ToString('N'))
    $capture=Join-Path $root 'artifacts/checks/measure'
    $run='    fn run(&mut self, cmd: Cmd, w: &mut Window, cx: &mut Context<Self>) {'
    foreach($variant in 'base','current'){
        $folder=Join-Path $work $variant
        New-Item $folder -ItemType Directory | Out-Null
        $ref=if($variant -eq 'base'){$Base}else{$Current}
        if($ref){
            $paths=@('Cargo.toml','Cargo.lock','windows')
            if(git ls-tree --name-only $ref prompts){$paths+='prompts'}
            git archive --format=tar --output="$work/$variant.tar" $ref @paths
            tar -xf "$work/$variant.tar" -C $folder
        }else{
            Copy-Item Cargo.toml,Cargo.lock,windows,prompts $folder -Recurse
        }
        if($Direct3D -and !(Test-Path "$folder/windows/src/capture.rs")){
            # Compare both sides with the same renderer features. Older trees
            # can borrow this harness only when the normal manifest matches.
            $plain=(Get-Content "$root/Cargo.toml" -Raw).Split('[features]')[0].Replace([string][char]13,'').Trim()
            if((Get-Content "$folder/Cargo.toml" -Raw).Replace([string][char]13,'').Trim() -cne $plain){throw 'Baseline with different dependencies needs its own Direct3D probe'}
            Copy-Item "$root/Cargo.toml","$root/Cargo.lock" $folder -Force
            Copy-Item "$root/windows/src/capture.rs" "$folder/windows/src"
            $p=Join-Path $folder 'windows/src/main.rs'
            $hook='let id = w.window_handle();'
            $code=(Get-Content $p -Raw).Replace($hook,'if background {capture::watch_frame_requests(w,cx);}'+$hook)
            ($code+[Environment]::NewLine+'mod capture;')|Set-Content $p
        }
        foreach($name in 'Cargo.toml','Cargo.lock'){
            $p=Join-Path $folder $name
            (Get-Content $p -Raw).Replace('name = "texeed-gpui"',('name = "texeed-profile-'+$variant+'"')) | Set-Content $p -NoNewline
        }
        $p=Join-Path $folder 'windows/src/main.rs'
        $code=Get-Content $p -Raw
        if(!$code.Contains($run)){throw "Workspace::run not found"}
        $code=$code.Replace($run,($run+' if cmd==Cmd::Side(1){probe::start(w,self.side!=1||!self.sidebar);}'))
        if($Markdown -or $Media -or $CodeBlocks){
            $code=$code.Replace($run,($run+' if cmd==Cmd::Mode {probe::start(w,!self.current().is_some_and(|t|t.instant()));}'))
        }
        if($Reading){
            $code=$code.Replace($run,($run+' if let Cmd::Tab(Key::Chat(i))=cmd {probe::start(w,i==1);}'))
        }
        ($code+[Environment]::NewLine+'mod probe;') | Set-Content $p -NoNewline
        Copy-Item "$PSScriptRoot/frame-probe.rs" "$folder/windows/src/probe.rs"
        if($variant -eq 'current' -or $FormTable){
            $ai=Join-Path $folder 'windows/src/ai/mod.rs'
            $code=Get-Content $ai -Raw
            $field='        row.form.values.insert(key.into(), value.clone());'
            $save='this.message = format!("保存 AI 草稿失败。{e:#}");'
            if(!$code.Contains($field) -or !$code.Contains($save)){throw 'No form hooks'}
            $code=$code.Replace($field,('if key=="checkbox:detail"{crate::probe::begin_edit(w,value=="true")}'+$field))
            $code=$code.Replace('&& let Err(e) = book.save()', '&& let Err(e) = {let result=book.save(); crate::probe::saved();result}')
            Set-Content $ai $code -NoNewline
        }
        cargo build --locked @features --target-dir "$root/target" --manifest-path "$folder/Cargo.toml"
    }
    New-Item $capture -ItemType Directory -Force|Out-Null
    foreach($mode in 'markdown','media','code'){
        if(($mode -eq 'markdown' -and !$Markdown) -or ($mode -eq 'media' -and !$Media) -or ($mode -eq 'code' -and !$CodeBlocks)){continue}
        $scene=if($mode -eq 'markdown'){'mdmath'}elseif($mode -eq 'code'){'ink'}else{'media'}
        foreach($variant in 'base','current'){
            & "$PSScriptRoot/test-window.ps1" -Scene $scene -Probe $variant -WaitMs 6600 | Format-List
            $data=Get-Content "$root/artifacts/checks/$scene-measure/stdout.txt" | Where-Object {$_ -match '^(true|false),'} |
                ConvertFrom-Csv -Header 'Instant','FirstUs','SecondUs','AllocatedBytes'
            if($data.Count -ne 22){throw "Unexpected number of Markdown switches $($data.Count)"}
            $data | Export-Csv "$capture/$mode-$variant.csv"
        }
    }
    foreach($variant in 'base','current'){
        & "$PSScriptRoot/test-window.ps1" -Scene measure -Probe $variant -WaitMs 5500 | Format-List
        $data=Get-Content "$capture/stdout.txt" | Where-Object {$_ -match '^(true|false),'} |
            ConvertFrom-Csv -Header 'Open','FirstUs','SecondUs','AllocatedBytes'
        if($data.Count -ne 22){throw "Unexpected number of frames $($data.Count)"}
        $data | Export-Csv "$capture/$variant.csv" -NoTypeInformation
        foreach($group in ($data | Select-Object -Skip 2 | Group-Object Open)){
            foreach($field in 'FirstUs','SecondUs','AllocatedBytes'){
                $samples=$group.Group | ForEach-Object {[long]$_.$field} | Sort-Object
                [pscustomobject]@{Variant=$variant;Open=$group.Name;Field=$field;Min=$samples[0];Median=(($samples[4]+$samples[5])/2);Max=$samples[-1]}
            }
        }
    }
    & "$PSScriptRoot/test-window.ps1" -Scene ai -Probe current -WaitMs 1400 | Format-List
    function Export-FormSample($sample,$name,$expected){
        $frame=$sample|Where-Object {$_ -match '^(true|false),'}|ConvertFrom-Csv -Header 'Checked','FirstUs','SecondUs','AllocatedBytes'
        $end=$sample|Where-Object {$_ -match '^saved,'}|ConvertFrom-Csv -Header 'Tag','Checked','SavedUs','TotalBytes'
        if($frame.Count -ne $expected -or $end.Count -ne $expected){throw "Incomplete samples. Frames $($frame.Count), saves $($end.Count)"}
        $result=for($i=0;$i -lt $frame.Count;$i++){
            if($frame[$i].Checked -ne $end[$i].Checked){throw 'Mismatch in delayed sample'}
            [pscustomobject]@{Checked=$frame[$i].Checked;FirstUs=$frame[$i].FirstUs;SecondUs=$frame[$i].SecondUs;AllocatedBytes=$frame[$i].AllocatedBytes;SavedUs=$end[$i].SavedUs;TotalBytes=$end[$i].TotalBytes}
        }
        $result|Export-Csv "$capture/$name.csv" -NoTypeInformation
    }
    Export-FormSample (Get-Content "$root/artifacts/checks/ai-measure/probe.txt") forms 23
    if($FormTable){
        foreach($variant in 'base','current'){
            & "$PSScriptRoot/test-window.ps1" -Scene unlock -Probe $variant -WaitMs 1600 | Format-List
            Export-FormSample (Get-Content "$root/artifacts/checks/unlock-measure/stdout.txt") "table-$variant" 22
        }
    }
    if($Reading){
        & "$PSScriptRoot/test-window.ps1" -Scene reading -Probe measure -WaitMs 1500 -CompareTypography:$CompareTypography | Format-List
        foreach($variant in 'base','current'){
            $data=Get-Content "$root/artifacts/checks/reading-measure/$variant.txt" | Where-Object {$_ -match '^(true|false),'} |
                ConvertFrom-Csv -Header 'SecondTab','FirstUs','SecondUs','AllocatedBytes'
            if($data.Count -ne 22){throw "Unexpected number of tab switches $($data.Count)"}
            $data | Export-Csv "$capture/reading-$variant.csv" -NoTypeInformation
        }
    }
}finally{$env:TEXEED_GPUI_CAPTURE=$oldCapture;Pop-Location}
