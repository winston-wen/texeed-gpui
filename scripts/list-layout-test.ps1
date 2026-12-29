[IO.File]::WriteAllText("$project/list.svg",'<svg width="536" height="65" xmlns="http://www.w3.org/2000/svg"><rect width="536" height="65" fill="#13b496"/></svg>')
Set-Content "$fixture/list-block-layout" 'layout'
$nl=[string][char]10
$cases=@(
    @('- 列表',2,1),
    @('1. 列表',3,1),
    @(("- 父项"+$nl+'  1. 子项'),5,2),
    @(("- 一级"+$nl+'  1. 二级'+$nl+'     - 三级'+$nl+'       1. 四级'),10,4)
)
$group=0
foreach($case in $cases){
    $group++
    $lead,$col,$depth=$case
    $pad=' '*$col
    $article=@('开头','',$lead,'',($pad+'| A | B |'),($pad+'|---|---|'),($pad+'| Alpha | Bravo |'),'',($pad+'$$'),($pad+'x^2+y^2'),($pad+'$$'),'',($pad+'![示例](list.svg)'),'','末段') -join $nl
    @{start='';tail=$article}|ConvertTo-Json -Compress|Set-Content "$fixture/exit-list-test" -Encoding utf8NoBOM
    Send-WindowKey 112
    $timer=[Diagnostics.Stopwatch]::StartNew()
    do{
        Start-Sleep -Milliseconds 250
        $v=Read-ListState
        $layout=$v.layout
    }until(($layout.table -and $layout.formula -and $layout.image) -or $timer.Elapsed.TotalSeconds -gt 8)
    $layout | ConvertTo-Json -Compress
    Save-Frame "listed-$group"
    if(!$layout.table -or !$layout.formula -or !$layout.image){throw 'Missing rich block'}
    $left=326+36*$depth
    foreach($kind in 'table','formula','image'){
        if([Math]::Abs($layout.$kind[0]-$left) -gt 1){throw "Misaligned $kind in group $group expected $left"}
    }
    if([Math]::Abs($layout.image[2]-536) -gt 1){throw 'Expected full image width'}
    Send-WindowClick ($layout.image[0]+20) ($layout.image[1]+20)
    $pos=$article.IndexOf('示例')
    $from=[Text.Encoding]::UTF8.GetByteCount($article.Substring(0,$pos))
    $s=(Read-ListState).selection
    if($s.start -ne $from -or $s.end -ne $from+6){throw "Expected alt text in group $group"}
    Send-ChatText '新图'
    if((Read-ListState).text -cne $article.Replace('示例','新图')){throw "Wrong alt in group $group"}
    Send-WindowKey 116
    Send-WindowKey 112
    Start-Sleep -Milliseconds 500
    $math=(Read-ListState).layout.formula
    Send-WindowClick ($math[0]+$math[2]/2) ($math[1]+$math[3]/2)
    $prefix=$article.Substring(0,$article.IndexOf('x^'))
    if((Read-ListState).cursor -ne [Text.Encoding]::UTF8.GetByteCount($prefix)){throw "Wrong math caret $group"}
    Save-Frame "edit-$group"
    Send-WindowKey 13
    if((Read-ListState).text -cne $article.Replace('x^',($nl+$pad+'x^'))){throw "Math split $group"}
    Send-WindowKey 116
    if((Read-ListState).text -cne $article){throw "Undo math $group"}
}
Send-WindowKey 121
if((Read-ListState).dirty -or [IO.File]::ReadAllText($file) -cne $article){throw 'List blocks not saved'}
$sourceSaved=$true
