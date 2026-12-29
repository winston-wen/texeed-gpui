// Offline Edge, one private context per palette.
const assert = require('node:assert/strict');
const {dirname, resolve} = require('node:path');
const {pathToFileURL} = require('node:url');
const {mkdirSync}=require('node:fs');
const {chromium}=require(require.resolve('playwright',{paths:[__dirname,dirname(process.execPath)]}));
(async()=>{
  const out=resolve(__dirname,'../artifacts/checks/upload-prototype');
  mkdirSync(out,{recursive:true});
  const browser=await chromium.launch({channel:'msedge',headless:true});
  try{
    for(const colorScheme of ['dark','light']){
      const context=await browser.newContext({colorScheme,offline:true,viewport:{width:1260,height:920}});
      const page=await context.newPage();
      page.setDefaultTimeout(5000);
      await page.goto(pathToFileURL(resolve(__dirname,'../prototypes/ai-chat-v02/queue.html')).href);
      const data=()=>page.evaluate(()=>JSON.parse(localStorage.getItem('texeed-gpui:queue-v1')));
      await page.fill('#draft','保留的主草稿');
      const initial=await data();
      await page.evaluate(()=>{
        const stream=File.prototype.stream;
        window.gates={};
        File.prototype.stream=function(){
          const f=this;
          return (async function*(){
            await new Promise((resolve,reject)=>window.gates[f.name]=pass=>pass?resolve():reject(Error('read failure')));
            yield* stream.call(f);
          })();
        };
      });
      const pick=name=>page.setInputFiles('#files',{name,mimeType:'text/plain',buffer:Buffer.from(name)});
      await pick('甲.txt');
      await pick('乙.txt');
      for(const selector of ['#guide','#enqueue','#list button:text("转为引导")']){
        assert(await page.locator(selector).first().isDisabled());
      }
      await page.click('#finish');
      assert(await page.locator('#send').isDisabled());
      assert.equal((await data()).paused,false);
      await page.evaluate(()=>window.gates['甲.txt'](false));
      assert.equal((await data()).paused,false);
      await page.evaluate(()=>window.gates['乙.txt'](true));
      await page.waitForFunction(()=>document.querySelector('#notice').textContent.includes('未能添加'));
      const after=await data();
      assert.equal(after.paused,true);
      assert.equal(after.draft,initial.draft);
      assert.deepEqual(after.items,initial.items);
      assert.deepEqual(after.files,['乙.txt']);
      await page.screenshot({path:resolve(out,'batch-'+colorScheme+'.png')});
      await page.reload();
      assert.deepEqual((await data()).files,after.files);
      await page.getByRole('button',{name:'继续排队'}).click();
      assert.equal((await data()).turns.at(-1).text,initial.items[0].text);
      await pick('丙.txt');
      await page.waitForFunction(()=>document.querySelector('#notice').textContent.includes('不包含新附件'));
      assert.deepEqual((await data()).items,initial.items.slice(1));
      assert.equal(await page.inputValue('#draft'),initial.draft);
      await context.close();
      console.log(colorScheme,'concurrent uploads, draft, snapshots, resume and reload verified');
    }
  }finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1});
