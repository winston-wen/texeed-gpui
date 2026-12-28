# Generate a WPF-format reading history for a directory that then moves.
param([Parameter(Mandatory)][string]$State,[switch]$Verify)
$ErrorActionPreference='Stop'
if(-not ('LegacyDirectory' -as [type])){
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
public static class LegacyDirectory {
    [DllImport("kernel32.dll",CharSet=CharSet.Unicode)]
    static extern Microsoft.Win32.SafeHandles.SafeFileHandle CreateFileW(string name,int access,int share,IntPtr security,int creation,int flags,IntPtr template);
    [DllImport("kernel32.dll")]
    static extern bool GetFileInformationByHandle(Microsoft.Win32.SafeHandles.SafeFileHandle handle,[Out] uint[] data);
    public static string Id(string dir) {
        using var h=CreateFileW(dir,0,7,IntPtr.Zero,3,0x02000000,IntPtr.Zero);
        uint[] info=new uint[13];
        if(!GetFileInformationByHandle(h,info))throw new Exception("Directory ID unavailable");
        var key=String.Format("directory:{0:X8}{1:X8}{2:X8}{3:X8}{4:X8}",info[7],info[11],info[12],info[2],info[1]);
        return Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(key)));
    }
}
"@
}
$old=Join-Path $State 'original'
$project=Join-Path $State 'renamed'
if($Verify){
    $key=[LegacyDirectory]::Id($project)
    $index=Get-Content "$project/.texeed/workspace.json" -Raw|ConvertFrom-Json
    if($index.Version -ne 1 -or $index.StorageId -ne $key){throw 'Mismatched directory index'}
    $snap=Get-Content "$State/layouts/$key.json" -Raw|ConvertFrom-Json
    if($snap.documents.Count -ne 3 -or $snap.chats.Count -ne 2 -or $snap.side -ne 2 -or $snap.sidebar_width -ne 318){throw 'Missing restored panels'}
    if($snap.layout.root.kind.Split.rows -or !$snap.layout.root.kind.Split.children[1].kind.Split.rows){throw 'Expected two rows at the right'}
    if($snap.layout.focused.Chat -ne 0 -or $snap.chats[0] -ne 'c1'){throw 'Missing focused conversation'}
    $source=$snap.documents |Where-Object file -eq 'main.tex'
    if($source.selections[0][0].end-$source.selections[0][0].start -ne 7 -or !$source.selections[0][1]){throw 'Wrong UTF-16 selection'}
    if(($snap.documents|Where-Object file -eq 'other.tex').manual_zoom -ne 1.35){throw 'Missing independent zoom'}
    if($snap.documents[$snap.active_source].file -ne 'main.tex'){throw 'Wrong active editor'}
    node --no-warnings "$PSScriptRoot/legacy-fixture.mjs" $State $key verify
    if($LASTEXITCODE){throw 'Original chat or drafts changed'}
    return
}
New-Item -ItemType Directory $old,"$State/ai/projects","$State/reading-history" |Out-Null
$key=[LegacyDirectory]::Id($old)
$prefix="% 示例"+[char]13+[char]10+"% "
$source=$prefix+'😀甲乙'+[char]13+[char]10+'\documentclass{article}\begin{document}First\newpage Second\end{document}'
[IO.File]::WriteAllText("$old/main.tex",$source)
Set-Content "$old/other.tex" '\documentclass{article}\begin{document}Other\end{document}'
Set-Content "$old/note.md" '# 旧项目的笔记'
Set-Content "$State/outside.tex" '% must not open'
$preview="@texeed:preview:$old\main.tex"
@{
    Version=1;Entry="$old\main.tex";MainEntries=@("$old\main.tex","$old\other.tex")
    ActivePreviewEntry="$old\main.tex"
    LeftTabs=@("$old\main.tex","$old\note.md","$old\..\outside.tex");LeftActive="$old\main.tex"
    RightTabs=@($preview,"@texeed:preview:$old\other.tex");RightActive=$preview
    PreviewDocks=@(@{Group=3;Active='@texeed:ai:c1';Tabs=@('@texeed:ai:c1','@texeed:ai-history');Focused=$true;Edge='Bottom'})
    DockLayout=@{Rows=$false;Share=0.44;First=@{Group=0};Second=@{Rows=$true;Share=0.4;First=@{Group=1};Second=@{Group=3}}}
    PreviewPositions=@{"$old\main.tex"=@{Page=2;FitWidth=$true;Zoom=1;X=260;Y=240};"$old\other.tex"=@{Page=1;FitWidth=$false;Zoom=1.35;X=240;Y=190}}
    Editors=@{"$old\main.tex"=@{CaretOffset=$prefix.Length;SelectionStart=$prefix.Length;SelectionLength=3}}
    Sidebar='search';SidebarWidth=318;SidebarExpanded=$true
}|ConvertTo-Json -Depth 10|Set-Content "$State/reading-history/$key.json" -Encoding utf8NoBOM
node --no-warnings "$PSScriptRoot/legacy-fixture.mjs" $State $key seed
if($LASTEXITCODE){throw 'Cannot create isolated legacy book'}
Push-Location $old
try{xelatex -no-shell-escape -halt-on-error -interaction=batchmode main.tex |Out-Null
    if($LASTEXITCODE){throw 'Could not prepare two-page preview'}
}finally{Pop-Location}
Rename-Item -LiteralPath $old -NewName 'renamed'
if([LegacyDirectory]::Id($project) -ne $key){throw 'Directory identity changed unexpectedly'}
