// Offline Edge, one private context per palette.
const assert = require('node:assert/strict');
const {dirname, resolve} = require('node:path');
const {pathToFileURL} = require('node:url');
const {mkdirSync}=require('node:fs');
const {chromium}=require(require.resolve('playwright',{paths:[__dirname,dirname(process.execPath)]}));
(async()=>{
  const out=resolve(__dirname,'../artifacts/checks/decision-prototype');
  mkdirSync(out,{recursive:true});
  const browser=await chromium.launch({channel:'msedge',headless:true});
  try{
    for(const colorScheme of ['dark','light']){
      const context=await browser.newContext({colorScheme,offline:true,viewport:{width:1260,height:920}});
      const page=await context.newPage();
      page.setDefaultTimeout(5000);
      await page.goto(pathToFileURL(resolve(__dirname,'../prototypes/ai-chat-v02/index.html')).href);
      const ask=page.locator('#ask'),draft=page.locator('#chat textarea');
      await ask.click();
      const dragbar=page.locator('dialog header');
      const rect=await dragbar.boundingBox();
      await page.mouse.move(rect.x+80,rect.y+20);
      await page.mouse.down();
      await page.mouse.move(rect.x+195,rect.y-100,{steps:10});
      await page.mouse.up();
      assert((await dragbar.boundingBox()).x>rect.x+90);
      await page.getByRole('button',{name:'其他意见'}).click();
      const field=page.locator('dialog textarea');
      await field.press('Control+Enter');
      assert(await field.isVisible());
      await field.fill('先补一个例子');
      await field.press('Enter');
      await page.keyboard.insertText('再做推导');
      await draft.click();
      await page.keyboard.insertText('继续写主草稿');
      await ask.click();
      assert.equal(await field.inputValue(),'先补一个例子\n再做推导');
      await page.screenshot({path:resolve(out,colorScheme+'.png')});
      await field.press('Control+Enter');
      await page.waitForFunction(()=>JSON.parse(localStorage.getItem('texeed-gpui-form-prototype-v1')||'{}').decision==='用户意见：先补一个例子\n再做推导');
      await ask.click();
      await page.locator('dialog header button').click();
      await page.waitForFunction(()=>JSON.parse(localStorage.getItem('texeed-gpui-form-prototype-v1')||'{}').decision?.startsWith('用户关闭'));
      await ask.click();
      await page.locator('dialog').getByRole('button',{name:'做推导',exact:true}).click();
      await page.waitForFunction(()=>JSON.parse(localStorage.getItem('texeed-gpui-form-prototype-v1')||'{}').decision==='用户选择：做推导');
      await page.reload();
      assert.equal(await draft.inputValue(),'继续写主草稿');
      await page.addInitScript(()=>document.addEventListener('readystatechange',()=>{
        if(document.readyState!=='interactive')return;
        scenarios[0].answer='单行 {{text:same}} 同步 {{text:same}}\n\n{{textarea:same}}\n\n{{radio:same:a:甲}} {{radio:same:b:乙}} {{radio:same:a:甲重复}}\n\n{{checkbox:same:复核}} {{checkbox:same:再复核}}';
      }));
      await page.reload();
      const choice=page.locator('fieldset input[type=radio]');
      const selected=()=>choice.evaluateAll(items=>items.map(item=>item.checked));
      await choice.first().click();
      assert.deepEqual(await selected(),[true,false,true]);
      await choice.nth(1).click();
      assert.deepEqual(await selected(),[false,true,false]);
      await choice.last().click();
      const single=page.locator('input[name="text:same"]');
      await single.first().fill('single');
      await page.locator('textarea[name="textarea:same"]').fill('multi');
      await page.locator('input[name="checkbox:same"]').first().check();
      await page.reload();
      assert.deepEqual(await selected(),[true,false,true]);
      assert.equal(await single.last().inputValue(),'single');
      assert.equal(await page.locator('textarea[name="textarea:same"]').inputValue(),'multi');
      assert.equal(await page.locator('input[name="checkbox:same"]').last().isChecked(),true);
      assert.equal(await draft.inputValue(),'继续写主草稿');
      await page.screenshot({path:resolve(out,'aliases-'+colorScheme+'.png')});
      await page.getByRole('button',{name:'确认并继续'}).click();
      const saved=await page.evaluate(()=>JSON.parse(localStorage.getItem('texeed-gpui-form-prototype-v1')).saved[0]);
      assert.deepEqual(saved,{'radio:same':'a','text:same':'single','textarea:same':'multi','checkbox:same':'true'});
      await context.close();
      console.log(colorScheme,'modeless question, feedback, close, choice and main draft verified');
    }
  }finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1});
