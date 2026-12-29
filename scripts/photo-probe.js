// Headless, offline Edge. No user clipboard or existing IndexedDB profile.
const assert = require('node:assert/strict');
const {dirname, resolve} = require('node:path');
const {pathToFileURL} = require('node:url');
const {mkdirSync}=require('node:fs');
const {chromium}=require(require.resolve('playwright',{paths:[__dirname,dirname(process.execPath)]}));

(async()=>{
    const out=resolve(__dirname,'../artifacts/checks/photo-prototype');
    mkdirSync(out,{recursive:true});
    const browser=await chromium.launch({channel:'msedge',headless:true});
    try {
        for(const colorScheme of ['dark','light']){
            const context=await browser.newContext({offline:true,colorScheme,viewport:{width:940,height:810}});
            const page=await context.newPage();
            page.setDefaultTimeout(8000);
            page.on('pageerror',e=>console.error(e));
            await page.goto(pathToFileURL(resolve(__dirname,'../prototypes/ai-chat-v02/paste.html')).href);
            await page.waitForFunction(()=>ready);
            const image=await page.evaluate(async()=>{
                const canvas = document.createElement('canvas');
                canvas.width=280;canvas.height=126;
                const c=canvas.getContext('2d');
                c.fillStyle='#3173cf';c.fillRect(0,0,280,126);
                c.fillStyle='white';c.fillRect(12,55,256,16);
                const blob=await new Promise(done=>canvas.toBlob(done));
                const clipboardData=new DataTransfer();
                clipboardData.items.add(new File([blob],'photo.png',{type:'image/png'}));
                for(let n=0;n<2;n++)await paste({target:$('#message'),clipboardData,preventDefault(){}});
                return state.entries[0].images[0];
            });
            await page.locator('#bar button').nth(1).click();
            await page.locator('#list input').last().uncheck();
            await page.locator('#send').click();
            await page.waitForSelector('#answers img');
            await page.reload();
            await page.waitForSelector('#answers img');
            const saved=await page.evaluate(()=>state);
            assert.equal(saved.entries.length,1);
            assert.equal(saved.entries[0].selected,false);
            assert.equal(saved.turns.length,1);
            assert.equal(saved.turns[0].entries.length,1);
            assert.equal(saved.turns[0].entries[0].images[0],image);
            assert.equal(saved.turns[0].message,'');
            assert.equal(await page.locator('#answers img').getAttribute('src'),image);
            await page.screenshot({path:resolve(out,colorScheme+'.png')});
            await page.goto(pathToFileURL(resolve(__dirname,'../prototypes/ai-chat-v02/marks.html')).href);
            const orbit=page.locator('#orbit button');
            await page.locator('#draft').fill('未发送');
            await orbit.click();
            await page.locator('#imageBox nav button').nth(1).click();
            assert.equal(await page.locator('#imageBox output').textContent(),'125%');
            await page.screenshot({path:resolve(out,'orbit-'+colorScheme+'.png')});
            const output=page.locator('#imageBox output');
            for(let n=0;n<12;n++)await page.keyboard.press('=');
            assert.equal(await output.textContent(),'800%');
            for(let n=0;n<25;n++)await page.keyboard.press('-');
            assert.equal(await output.textContent(),'5%');
            await page.locator('#imageBox nav button').nth(2).click();
            assert.equal(await output.textContent(),'100%');
            await page.keyboard.press('Escape');
            await orbit.click({button:'right'});
            await page.locator('#add').click();
            assert.equal(await page.locator('#labelText').inputValue(),'[图片] 轨道示意图');
            await page.locator('#save').click();
            await page.reload();
            await page.keyboard.press('Control+g');
            await page.locator('#items button').first().click();
            assert.equal(await orbit.evaluate(e=>e===document.activeElement),true);
            assert.equal(await page.locator('#draft').inputValue(),'未发送');
            await page.screenshot({path:resolve(out,'bookmark-'+colorScheme+'.png')});
            const sample='A👩🏽‍💻B🇨🇳C1️⃣D🙂E👨‍👩‍👧‍👦F';
            const draft=page.locator('#draft');
            await draft.fill(sample);
            assert.ok(await page.evaluate(async()=> (await document.fonts.load('15px "TeXeed Emoji"','🙂')).length));
            await draft.press('Home');
            await draft.press('ArrowRight');
            await draft.press('Shift+ArrowRight');
            assert.equal(await draft.evaluate(e=>e.value.slice(e.selectionStart,e.selectionEnd)),'👩🏽‍💻');
            await page.screenshot({path:resolve(out,'emoji-'+colorScheme+'.png')});
            await draft.press('Backspace');
            assert.equal(await draft.inputValue(),sample.replace('👩🏽‍💻',''));
            await draft.press('Control+z');
            assert.equal(await draft.inputValue(),sample);
            await page.goto(pathToFileURL(resolve(__dirname,'../prototypes/ai-chat-v02/annotate.html')).href);
            const raw=await page.evaluate(()=>{
                const record={draft:'保留草稿',entries:[],turns:[{q:'这两个地方怎么改？',entries:[
                    {title:'运动.md',text:'速度等于路程除以时间',note:'单位'},
                    {title:'PDF 第 1 页',text:'圈选区域',image:paper.toDataURL()}
                ]}]};
                const raw=JSON.stringify(record);
                localStorage.setItem(key,raw);
                return raw;
            });
            await page.reload();
            const refs=page.locator('#chat .source');
            await refs.first().click();
            assert.match(await page.locator('.excerpt').innerText(),/速度等于路程除以时间/);
            await refs.last().click();
            assert.equal(await page.locator('.excerpt').count(),1);
            await page.screenshot({path:resolve(out,'snapshot-'+colorScheme+'.png')});
            await page.locator('.shot').press('Enter');
            await page.locator('#imageBox[open]').waitFor();
            await page.keyboard.press('=');
            await page.keyboard.press('Escape');
            await page.locator('#imageBox').waitFor({state:'hidden'});
            assert.equal(await page.locator('.excerpt').count(),1);
            await page.keyboard.press('Escape');
            assert.equal(await page.locator('.excerpt').count(),0);
            await refs.first().click();
            await refs.first().click();
            assert.equal(await page.locator('.excerpt').count(),0);
            assert.equal(await page.evaluate(()=>localStorage.getItem(key)),raw);
            await context.close();
        }
    }finally{await browser.close()}
    console.log('Verified image-only submission, zoom, bookmark navigation, drafts and reload');
})().catch(e=>{console.error(e);process.exitCode=1});
