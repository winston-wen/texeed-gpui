param([string]$Base='3a21bc8')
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
        if($variant -eq 'base'){
            git archive --format=tar --output="$work/base.tar" $Base Cargo.toml Cargo.lock windows
            tar -xf "$work/base.tar" -C $folder
        }else{
            Copy-Item Cargo.toml,Cargo.lock,windows $folder -Recurse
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
}finally{Pop-Location}
