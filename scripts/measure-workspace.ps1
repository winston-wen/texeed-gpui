param([string]$Base='3a21bc8',[string]$Current)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$root=Split-Path $PSScriptRoot
Push-Location $root
try{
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
        foreach($name in 'Cargo.toml','Cargo.lock'){
            $p=Join-Path $folder $name
            (Get-Content $p -Raw).Replace('name = "texeed-gpui"',('name = "texeed-profile-'+$variant+'"')) | Set-Content $p -NoNewline
        }
        $p=Join-Path $folder 'windows/src/main.rs'
        $code=Get-Content $p -Raw
        if(!$code.Contains($run)){throw "Workspace::run not found"}
        $code=$code.Replace($run,($run+' if cmd==Cmd::Side(1){probe::start(w,self.side!=1||!self.sidebar);}'))
        ($code+[Environment]::NewLine+'mod probe;') | Set-Content $p -NoNewline
        Copy-Item "$PSScriptRoot/frame-probe.rs" "$folder/windows/src/probe.rs"
        if($variant -eq 'current'){
            $ai=Join-Path $folder 'windows/src/ai/mod.rs'
            $code=Get-Content $ai -Raw
            $field='        row.form.values.insert(key.into(), value.clone());'
            $save='this.message = format!("保存 AI 草稿失败。{e:#}");'
            if(!$code.Contains($field) -or !$code.Contains($save)){throw 'No form hooks'}
            $code=$code.Replace($field,('if key=="checkbox:detail"{crate::probe::begin_edit(w,value=="true")}'+$field))
            $code=$code.Replace('&& let Err(e) = book.save()', '&& let Err(e) = {let result=book.save(); crate::probe::saved();result}')
            Set-Content $ai $code -NoNewline
        }
        cargo build --locked --target-dir "$root/target" --manifest-path "$folder/Cargo.toml"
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
    $sample=Get-Content "$root/artifacts/checks/ai/probe.txt"
    $frame=$sample|Where-Object {$_ -match '^(true|false),'}|ConvertFrom-Csv -Header 'Checked','FirstUs','SecondUs','AllocatedBytes'
    $end=$sample|Where-Object {$_ -match '^saved,'}|ConvertFrom-Csv -Header 'Tag','Checked','SavedUs','TotalBytes'
    if($frame.Count -ne 23 -or $end.Count -ne 23){throw "Incomplete samples. Frames $($frame.Count), saves $($end.Count)"}
    $result=for($i=0;$i -lt $frame.Count;$i++){
        if($frame[$i].Checked -ne $end[$i].Checked){throw 'Mismatch in delayed sample'}
        [pscustomobject]@{Checked=$frame[$i].Checked;FirstUs=$frame[$i].FirstUs;SecondUs=$frame[$i].SecondUs;AllocatedBytes=$frame[$i].AllocatedBytes;SavedUs=$end[$i].SavedUs;TotalBytes=$end[$i].TotalBytes}
    }
    $result|Export-Csv "$capture/forms.csv" -NoTypeInformation
}finally{Pop-Location}
