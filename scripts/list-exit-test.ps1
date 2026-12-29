# Invoked inside test-window.ps1. F1 seeds the editor, F2 uses the in-memory clipboard.
# The test build also replaces the Markdown-specific format reader.
[IO.File]::WriteAllText("$fixture/grid.txt","甲`r`n乙")
function Read-ExitState {
    Send-WindowKey 123
    Get-Content "$fixture/source.json" -Raw | ConvertFrom-Json
}
function Assert-ExitState($actual,[string]$prefix,[string]$rest,[string]$phase){
    $offset=[Text.Encoding]::UTF8.GetByteCount($prefix)
    if($actual.cursor -ne $offset -or $actual.text -cne ($prefix+$rest)){
        throw "List exit $index $phase at $($actual.cursor), expected $offset. Actual tail $($actual.text.Substring([Math]::Max(0,$actual.text.Length-75)))"
    }
}
function Invoke-ListExit([string]$item,[string]$tail,[string]$insert,[string]$rest,[switch]$Paste,[switch]$Long){
    $start=if($Long){("这是一个很长的段落。`n`n"*1500)+$item}else{"前文`n`n"+$item}
    @{start=$start;tail=$tail}|ConvertTo-Json -Compress|Set-Content "$fixture/exit-list-test" -Encoding utf8NoBOM
    Send-WindowKey 112
    Start-Sleep -Milliseconds 300
    Assert-ExitState (Read-ExitState) $start $tail setup
    if($Long){
        Save-Frame "setup-$index"
        foreach($k in 1..2){
            [void][WindowCheck]::PostMessage($hwnd,0x100,13,1)
            [void][WindowCheck]::PostMessage($hwnd,0x101,13,-1073741823)
        }
        Send-ChatText 'Z'
        Start-Sleep -Milliseconds 800
    }else{
        Send-WindowKey 13
        $continued=Read-ExitState
        Send-WindowKey 13
        $blank=Read-ExitState
        if($blank.cursor -le [Text.Encoding]::UTF8.GetByteCount($start)){throw "List exit $index misplaced blank"}
        if($index -eq 0){Save-Frame exited}
        if($Paste){Send-WindowKey 113}else{Send-ChatText 'Z'}
    }
    $result=Read-ExitState
    Assert-ExitState $result ($start+$insert) $rest result
    if($Long -or $index -eq 0){Save-Frame "entered-$index"}
    Send-WindowKey 116
    if($Long){
        "Caret $index at $($result.caret)"
        if(!$result.caret -or $result.caret[1] -gt 699 -or $result.caret[1] -lt 72){throw "Long exit $index clipped"}
        Send-ChatText 'K'
        Assert-ExitState (Read-ExitState) ($start+$insert.Replace('Z','K')) $rest retype
    }else{
        $undo=Read-ExitState
        if($blank.text -cne $undo.text -or $blank.cursor -ne $undo.cursor){throw "List exit $index undo typing"}
        Send-WindowKey 116
        $undo=Read-ExitState
        if($continued.text -cne $undo.text){throw "List exit $index undo exit"}
        Send-WindowKey 116
        Assert-ExitState (Read-ExitState) $start $tail undo
        Send-WindowKey 117
        Send-WindowKey 117
        $redo=Read-ExitState
        if($blank.text -cne $redo.text -or $blank.cursor -ne $redo.cursor){throw "List exit $index redo exit"}
        Send-WindowKey 117
        Assert-ExitState (Read-ExitState) ($start+$insert) $rest redo
    }
    if($index -eq 18){
        Send-WindowKey 121
        $expected=$start+$insert+$rest
        if($LightTheme){$expected=$expected.Replace("`n","`r`n")}
        if([IO.File]::ReadAllText($file) -cne $expected){throw "List exit $index saved inconsistent line endings"}
    }
    if($index -eq 26){
        Send-WindowKey 13
        Send-WindowKey 116
        Send-WindowKey 116
        Send-ChatText 'X'
        Assert-ExitState (Read-ExitState) ($start+$insert.Replace('Z','X')) $rest crossed
    }
    "Verified list exit $index"
}
Send-WindowClick 455 191
$index=0
foreach($marker in '- ','10. ','- [x] ','- [ ] '){
    Invoke-ListExit ($marker+'事项') "`n`n后文" "`n`nZ" "`n`n后文";$index++
    Invoke-ListExit ($marker+'事项') "`n- 后项" "`n`nZ" "`n`n- 后项";$index++
    Invoke-ListExit ($marker+'事项') '' "`n`nZ" '';$index++
    Invoke-ListExit ($marker+'事项') '' "`n`n甲`n乙" '' -Paste;$index++
}
Invoke-ListExit '- 事项' "`n" "`n`nZ" "`n";$index++
Invoke-ListExit '- 事项' "`n`n`n`n后文" "`n`nZ" "`n`n`n`n后文";$index++
Invoke-ListExit '- 事项' "`n`n后文" "`n`n甲`n乙" "`n`n后文" -Paste;$index++
Invoke-ListExit "- 父项`n  - 子项" "`n`n后文" "`n  `n  Z" "`n`n后文";$index++
Invoke-ListExit "1. 父项`n   - [x] 子项" '' "`n   `n   甲`n   乙" '' -Paste;$index++
Invoke-ListExit "- 父项`n  - 子项`n    - 孙项" "`n`n后文" "`n    `n    甲`n    乙" "`n`n后文" -Paste;$index++
Invoke-ListExit '> - 引用' "`n`n后文" "`n>`n> Z" "`n`n后文";$index++
Invoke-ListExit '> - 引用' "`n`n后文" "`n>`n> 甲`n> 乙" "`n`n后文" -Paste;$index++
Invoke-ListExit '- 末项' '' "`n`nZ" '' -Long;$index++
Invoke-ListExit '> - 引用' '' "`n>`n> Z" '' -Long;$index++
Invoke-ListExit "- 父项`n  - 子项" '' "`n  `n  Z" '' -Long
Send-WindowKey 121
if((Read-ExitState).dirty){throw "List exit retained unsaved changes"}
$sourceSaved=$true
