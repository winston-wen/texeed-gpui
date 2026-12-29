# Seed the caret, then use ordinary Enter, typing, Undo and Redo.
# Click the fourth-level checkbox without focusing the text first.
@{start='';tail=$base}|ConvertTo-Json -Compress|Set-Content "$fixture/exit-list-test" -Encoding utf8NoBOM
$original=Read-ListState
Send-WindowClick 447 191
Save-Frame unchecked
if((Read-ListState).text -cne $base.Replace('[x]','[ ]')){throw 'Checkbox hit missed'}
Send-WindowClick 447 191
Save-Frame checked
$restored=Read-ListState
if($restored.text -cne $base -or $restored.cursor -ne $original.cursor){throw 'Checkbox or caret not restored'}
$nl=[string][char]10
$cases=@(
    @('- 列表','  '),
    @('1. 列表','   '),
    @(("- 父项"+$nl+'  1. 子项'),'     '),
    @(("- 一级"+$nl+'  1. 二级'+$nl+'     - 三级'+$nl+'       1. 四级'),'          '),
    @('- ','  ')
)
function Assert-BlockState([string]$left,[string]$right,[string]$step){
    $v=Read-ListState
    $want=[Text.Encoding]::UTF8.GetByteCount($left)
    if(!$v.focused -or !$v.page_focused -or $v.text -cne ($left+$right) -or $v.cursor -ne $want){
        Save-Frame "failed-$group-$step"
        throw "List block $group $open $step expected $want in $(($left+$right)|ConvertTo-Json -Compress), got $($v.cursor) in $($v.text|ConvertTo-Json -Compress)"
    }
}
$group=0
foreach($case in $cases){
    $group++
    $lead,$pad=$case
    $head='开头'+$nl+$nl+$lead
    if($group -ne 5){$head+=$nl+$nl+$pad}
    foreach($open in '$$','\[','| A | B |'){
        $start=$head+$open
        @{start=$start;tail=''}|ConvertTo-Json -Compress|Set-Content "$fixture/exit-list-test" -Encoding utf8NoBOM
        Send-WindowKey 112
        Send-WindowKey 13
        $left=$start+$nl+$pad
        if($open.StartsWith('|')){
            $left+='| --- | --- |'+$nl+$pad+'| '
            $right=' |  |'
            if(!(Read-ListState).cell){Save-Frame "no-cell-$group";throw "Grid not focused at $group"}
        }else{
            $right=$nl+$pad+$(if($open -eq '$$'){'$$'}else{'\]'})
        }
        Assert-BlockState $left $right 'create'
        Send-ChatText 'x'
        Assert-BlockState ($left+'x') $right 'typed'
        if($group -in 1,4,5){Save-Frame "block-$group-$($open[0] -eq '|')"}
        Send-WindowKey 116
        Send-WindowKey 116
        if((Read-ListState).text -cne $start){throw "Undo $group $open"}
        Send-WindowKey 117
        Send-WindowKey 117
        Assert-BlockState ($left+'x') $right 'redo'
        "Verified $group $open"
    }
}
Send-WindowKey 121
if((Read-ListState).dirty -or [IO.File]::ReadAllText($file) -cne ($left+'x'+$right)){throw 'List blocks not saved'}
$sourceSaved=$true
