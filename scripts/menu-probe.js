// Expected order, separators and shortcuts follow MainWindow.xaml (bcf37488).
// Conditional rows follow MainWindow.Markdown, .Welcome, .PdfExport and .AiWorkspace.
// Only the temporary source-test executable can export these rows.
const assert=require('node:assert/strict');
const {readFileSync}=require('node:fs');
const {join}=require('node:path');
const [fixture,mode,theme]=process.argv.slice(2);
const read=name=>JSON.parse(readFileSync(join(fixture,name+'.json'),'utf8'));
const md=mode==='md', tex=mode==='tex', project=md||tex;
const item=(title,action,shortcut='',enabled=true,checked=false)=>({title,action,shortcut,enabled,checked});
const rule=item('',null,'',false);
function check(name,{locked=false,source=false,wrap=true,sidebar=true,building=false}={}){
    const actual=read(name);
    const modeTitle=locked?'只读预览':source?'切换到即时编辑':md?'切换到源码':'切换注释';
    assert.deepEqual(actual.titles,['文件(F)','编辑(E)','视图(V)','排版(B)','帮助(H)','AI(A)']);
    const groups=[
        [item('新建文档…','New','Ctrl+N'),item('打开文档…','Open','Ctrl+O'),item('作为独立项目打开…','Separate'),
         item('最近打开','Panel(Recent)','',project),rule,item(md?'保存':'保存并编译','Save','Ctrl+S'),
         item('重新加载项目','Refresh'),item('导出 PDF','Panel(Export)','',tex),item('打印与预览…','Print','Ctrl+P'),rule,item('退出','Exit')],
        [item('查找','Find','Ctrl+F'),item('替换','Replace','Ctrl+H'),
         ...(md&&!source&&!locked?[item('插入表格','Table','Ctrl+T')]:[]),
         item(modeTitle,'Mode','Ctrl+/',!locked),item('增加缩进','Indent'),item('减少缩进','Outdent'),
         item('格式化文档','Format','Ctrl+Shift+F',!md)],
        [item('主题','Panel(Themes)'),item('自动换行','Wrap','Alt+Z',true,wrap),
         item('工作区','Sidebar','Ctrl+B',true,sidebar),item('全屏','Fullscreen','F11')],
        [item('编译文档','Build','Ctrl+Enter'),item('停止编译','Stop','',building),item('显示项目主文件预览','Preview'),
         item('定位到 PDF','Sync','Ctrl+J'),rule,item('实时预览','Live'),item('设置…','Settings')],
        [item('快捷键与使用说明','Help'),item('关于 TeXeed','About')],
        [item('AI 对话','Ai'),item('AI 设置','AiSettings'),rule,item('其他','Panel(Chats)','',false),item('管理 AI 会话历史','History')]
    ];
    for(const [i,group] of groups.entries()){
        try{assert.deepEqual(actual.groups[i],group)}
        catch(e){console.error(mode,name,actual.titles[i]);throw e}
    }
    assert.equal(actual.groups.length,groups.length);
    assert.deepEqual(actual.themes,[
        item('One Dark Pro Ristretto','Theme(Some("ristretto"))','',true,theme==='ristretto'),
        item('GitHub Light Default','Theme(Some("github-light-default"))','',true,theme==='github-light-default'),
        rule,item('重新加载当前主题','Theme(None)'),item('打开主题文件夹','ThemeFolder')
    ]);
    assert.deepEqual(actual.other,[]);
    assert.equal(actual.recent.length,Number(project));
    if(project)assert.ok(actual.recent[0].title.endsWith('main.'+mode));
}
check('normal');
if(md){
    check('locked',{locked:true});
    check('blocked',{locked:true});
    check('source',{source:true});
    check('restored');
}
check('wrap',{wrap:false});
if(tex){
    check('sidebar',{wrap:false,sidebar:false});
    check('compiling',{wrap:false,sidebar:false,building:true});
    check('finished',{wrap:false,sidebar:false});
    const {groups,other}=read('chats');
    const group=groups[5];
    assert.deepEqual(group.map(r=>r.title),['AI 对话','AI 设置','','12345678901234👩🏽‍💻…','会话 6','会话 5','会话 4','会话 3','其他','管理 AI 会话历史']);
    assert.equal(group.at(-2).enabled,true);
    assert.deepEqual(other.map(r=>r.title),['会话 2','会话 1']);
    const sent=group.slice(3,8).concat(other);
    assert.equal(new Set(sent.map(r=>r.action)).size,7);
    assert.ok(sent.every(r=>r.enabled && r.action.startsWith('Chat(')));
}
console.log('Verified six menu groups and dynamic rows',mode,theme);
