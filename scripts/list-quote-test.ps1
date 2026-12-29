# Mirror the two paste paths in the isolated keyboard driver.
[IO.File]::WriteAllText("$fixture/grid.txt","甲`r`n乙")
Send-WindowClick 455 191
$failures=0
$number=0
$cases=@(
    @('- > ','  > ',"`n`n  ",'- '),
    @('1. > ','   > ',"`n`n   ",'1. '),
    @('- > > ','  > > ',"`n  >`n  > ",'- > '),
    @('> - ','>   ',"`n>`n> ", '> '),
    @("- > 前文`n  > ", '  > ',"`n  `n  ",'- > 前文'),
    @("- 之前`n`n  > ", '  > ',"`n  `n  ","- 之前`n`n  ")
)
foreach($case in $cases){
    $head,$prefix,$outdent,$back=$case
    $item=$head -eq '> - '
    $para=if($item){"`n> - "}else{"`n"+$prefix.TrimEnd()+"`n"+$prefix}
    $next=if($item){"`n> - "}else{''}
    $last=$outdent.Substring($outdent.LastIndexOf("`n")+1)
    $actions=@(
        @('Enter',13,($head+"ABC"+$para+'Z|DEF'),2),
        @('Soft',119,($head+"ABC`n"+$prefix+'Z|DEF'),2),
        @('Home',36,($head+'Z|ABCDEF'),1),
        @('HomeBack',36,($back+'Z|ABCDEF'),2),
        @('EndExit',13,($head+'ABCDEF'+$outdent+'Z|'),3),
        @('Paste',0,($head+"ABC甲`n"+$prefix+'乙|'+$next+'DEF'),1),
        @('EndPaste',13,($head+'ABCDEF'+$para+"甲`n"+$prefix+'乙|'),2),
        @('EndExitPaste',13,($head+'ABCDEF'+$outdent+"甲`n"+$last+'乙|'),3)
    )
    foreach($action in $actions){
        $label,$key,$expected,$steps=$action
        $number++
        $start="开头`n`n"+$head+'ABC'
        $tail="`n`n末尾"
        if($label.StartsWith('End')){$start+='DEF'}else{$tail='DEF'+$tail}
        @{start=$start;tail=$tail}|ConvertTo-Json -Compress|Set-Content "$fixture/exit-list-test" -Encoding utf8NoBOM
        Send-WindowKey 112
        if($key){Send-WindowKey $key}
        if($label -eq 'HomeBack'){Send-WindowKey 8}
        if($label.StartsWith('EndExit')){Send-WindowKey 13}
        if($label.EndsWith('Paste')){Send-WindowKey 113}else{Send-ChatText 'Z'}
        $v=Read-ListState
        $body="开头`n`n"+$expected+"`n`n末尾"
        $cursor=[Text.Encoding]::UTF8.GetByteCount($body.Split('|')[0])
        if($number -in 1,3,6,17,25,33,41){Save-Frame "quote-$number"}
        if($v.text -cne $body.Replace('|','') -or $v.cursor -ne $cursor){
            $failures++
            "Mismatch $number $label at $($v.cursor)/$cursor expected $($body|ConvertTo-Json -Compress) actual $($v.text|ConvertTo-Json -Compress)"
            continue
        }
        foreach($j in 1..$steps){Send-WindowKey 116}
        if((Read-ListState).text -cne ($start+$tail)){$failures++;"Undo failed $number $label";continue}
        foreach($j in 1..$steps){Send-WindowKey 117}
        $redo=Read-ListState
        if($redo.text -cne $v.text -or $redo.cursor -ne $cursor){$failures++;"Redo failed $number $label";continue}
        "Verified $number $label"
    }
}
if($failures){throw "Quote actions failed $failures / $number"}
$article="开头`n`n- > 首行`n  > 续行`n`n- > > 两层`n  > > 继续`n`n- 父项`n  - > 子项`n    > 第二行`n`n10. > 有序`n省略标记`n`n> - > 内外`n>   > 末行`n`n末段"
$columns=@()
foreach($pair in @(@('首行','续行'),@('两层','继续'),@('子项','第二行'),@('有序','省略标记'),@('内外','末行'))){
    $coords=@()
    foreach($word in $pair){
        $index=$article.IndexOf($word)
        @{start=$article.Substring(0,$index);tail=$article.Substring($index)}|ConvertTo-Json -Compress|Set-Content "$fixture/exit-list-test" -Encoding utf8NoBOM
        Send-WindowKey 112
        $v=Read-ListState
        if(!$v.caret -or $v.text -cne $article){throw "Quote caret missing at $word"}
        $coords+=,$v.caret
    }
    $x=$coords[0][0]
    $columns+=$x
    "Quote pair $pair x=$x / $($coords[1][0]) y=$($coords[0][1]) / $($coords[1][1])"
    if([math]::Abs($x-$coords[1][0]) -gt 1 -or [math]::Abs($coords[1][1]-$coords[0][1]-27) -gt 1){throw "Quote alignment $pair"}
}
Save-Frame columns
if($columns[1] -le $columns[0] -or [math]::Abs($columns[2]-$columns[0]-36) -gt 1 -or [math]::Abs($columns[3]-$columns[0]) -gt 1 -or $columns[4] -le $columns[0]){throw "Inconsistent quote columns $columns"}
# A solid swatch makes the left edge measurable in both themes.
[IO.File]::WriteAllText("$project/quote-item.svg",'<svg width="360" height="84" xmlns="http://www.w3.org/2000/svg"><rect width="360" height="84" fill="#13b496"/></svg>')
$quote="开头`n`n- > 首行`n  > 续行`n  >`n  > ![图](quote-item.svg)`n`n末段"
@{start='';tail=$quote}|ConvertTo-Json -Compress|Set-Content "$fixture/exit-list-test" -Encoding utf8NoBOM
Send-WindowKey 112
Start-Sleep -Milliseconds 800
Save-Frame pictureColumn
$rect=Get-TestBounds
$origin=[WindowCheck+Rect]::new()
[void][WindowCheck]::ClientToScreen($hwnd,[ref]$origin)
$bitmap=[Drawing.Bitmap]::new("$fixture/pictureColumn.png")
try{
    $x0=$origin.Left-$rect.Left
    $first=$null
    for($y=[int](188*$scale);$y -lt 420*$scale -and $null -eq $first;$y+=3){
        for($x=[int](320*$scale);$x -lt 425*$scale;$x++){
            $color=$bitmap.GetPixel($x0+$x,$y)
            if($color.R -lt 35 -and $color.G -gt 165 -and $color.B -gt 135){
                $first=$x/$scale
                break
            }
        }
    }
    "Picture x=$first / $($columns[0]) DIP"
    if($null -eq $first -or [math]::Abs($first-$columns[0]) -gt 1){throw "Incorrect picture column"}
}finally{$bitmap.Dispose()}
Send-WindowKey 121
if((Read-ListState).dirty){throw 'Quote changes not saved'}
$sourceSaved=$true
