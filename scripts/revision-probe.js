// Exercise the prototype without using the live browser profile.
const assert=require('node:assert/strict');
const {dirname,resolve}=require('node:path');
const {pathToFileURL}=require('node:url');
const {mkdirSync}=require('node:fs');
const {chromium}=require(require.resolve('playwright',{paths:[__dirname,dirname(process.execPath)]}));
(async()=>{
 const out=resolve(__dirname,'../artifacts/checks/revision-prototype');
 mkdirSync(out,{recursive:true});
 const browser=await chromium.launch({channel:'msedge',headless:true});
 try{
  for(const colorScheme of ['dark','light']){
   const ctx=await browser.newContext({offline:true,colorScheme,viewport:{width:1280,height:900}});
   const page=await ctx.newPage();
   page.setDefaultTimeout(4000);
   await page.goto(pathToFileURL(resolve(__dirname,'../prototypes/ai-chat-v02/revise.html')).href);
   const sections=page.locator('article section');
   const right=async i=>sections.nth(i).click({button:'right'});
   const menu=page.locator('menu');
   const action=name=>menu.getByText(name,{exact:true});
   const draft=page.locator('#message');
   await draft.fill('未发送');
   await right(1);
   await action('整理这一段').click();
   await page.keyboard.press('ArrowUp');
   assert.equal(await sections.first().locator('textarea').inputValue(),'平均速度');
   await page.keyboard.press('ArrowRight');
   assert((await sections.nth(1).locator('textarea').inputValue()).startsWith('小车'));
   await right(2);
   await action('段落类型　›').hover();
   await action('3 级标题').click();
   await page.keyboard.press('Escape');
   assert((await sections.nth(2).innerText()).includes('[1:1.0.1]'));
   await right(1);
   await action('选择段落').click();
   await right(1);
   assert(await action('删除所选 0 段').isDisabled());
   await page.keyboard.press('Escape');
   await sections.nth(2).click();
   await page.keyboard.press('Escape');
   assert.equal(await page.locator('section[role=button]').count(),0);
   await right(1);
   await action('选择段落').click();
   await sections.nth(1).click();
   await sections.nth(2).click();
   await right(3);
   await page.screenshot({path:resolve(out,colorScheme+'.png')});
   await action('删除所选 2 段').click();
   assert.equal(await sections.count(),4);
   await page.keyboard.press('Control+z');
   assert.equal(await sections.count(),6);
   await page.keyboard.press('Control+y');
   assert.equal(await sections.count(),4);
   await page.keyboard.press('Control+s');
   await page.reload();
   assert.equal(await sections.count(),4);
   assert.equal(await draft.inputValue(),'未发送');
   await page.locator('#historyButton').click();
   assert.equal(await page.locator('#versions pre').count(),2);
   await ctx.close();
   console.log(colorScheme,'verified paragraph selection and saved history');
  }
 }finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1});
