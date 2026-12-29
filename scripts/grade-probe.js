// Offline Edge, one private context per palette.
const assert = require('node:assert/strict');
const {dirname, resolve} = require('node:path');
const {pathToFileURL} = require('node:url');
const {mkdirSync}=require('node:fs');
const {chromium}=require(require.resolve('playwright',{paths:[__dirname,dirname(process.execPath)]}));
(async()=>{
  const out=resolve(__dirname,'../artifacts/checks/grade-prototype');
  mkdirSync(out,{recursive:true});
  const browser=await chromium.launch({channel:'msedge',headless:true});
  try{
    for(const colorScheme of ['dark','light']){
      const context=await browser.newContext({colorScheme,offline:true,viewport:{width:1260,height:920}});
      const page=await context.newPage();
      page.setDefaultTimeout(5000);
      await page.goto(pathToFileURL(resolve(__dirname,'../prototypes/ai-chat-v02/grade.html')).href);
      const sum=page.locator('#sum'),odd=page.locator('#odd');
      await page.click('#grade');
      const details=()=>page.evaluate(()=>['sum','odd'].map(id=>{
        const ref=document.getElementById(id).getAttribute('aria-describedby');
        return document.getElementById(ref)?.getAttribute('aria-label')??'';
      }));
      const check='AI 判定为正确\n3 是奇数。';
      assert.deepEqual(await details(),['AI 判定为错误\n试着把两对物品放在一起。',check]);
      const tree=await page.locator('#practice').ariaSnapshot();
      assert.match(tree,/试着把两对物品放在一起/);
      await page.screenshot({path:resolve(out,'feedback-'+colorScheme+'.png')});
      await sum.fill('4');
      assert.deepEqual(await details(),['',check]);
      await page.reload();
      assert.equal(await sum.inputValue(),'4');
      assert.deepEqual(await details(),['',check]);
      await odd.uncheck();
      assert.deepEqual(await details(),['','']);
      await sum.fill('');
      await page.click('#grade');
      assert.match((await details())[0],/待核实/);
      await context.close();
      console.log(colorScheme,'feedback attached to controls and invalidated independently');
    }
  }finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1});
