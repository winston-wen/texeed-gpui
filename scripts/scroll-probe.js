// Offline Edge, isolated profile, seeded from the prototype's own saved shape.
const assert=require('node:assert/strict');
const {dirname,resolve}=require('node:path');
const {pathToFileURL}=require('node:url');
const {mkdirSync}=require('node:fs');
const {chromium}=require(require.resolve('playwright',{paths:[__dirname,dirname(process.execPath)]}));

(async()=>{
    const out=resolve(__dirname,'../artifacts/checks/scroll-prototype');
    mkdirSync(out,{recursive:true});
    const browser=await chromium.launch({channel:'msedge',headless:true,ignoreDefaultArgs:['--hide-scrollbars']});
    try{
        for(const colorScheme of ['light','dark']){
            const context=await browser.newContext({offline:true,colorScheme,viewport:{width:990,height:785}});
            const page=await context.newPage();
            page.setDefaultTimeout(5000);
            await page.goto(pathToFileURL(resolve(__dirname,'../prototypes/ai-chat-v02/index.html')).href);
            await page.evaluate(()=>{
                const history=Array.from({length:36},(_,i)=>'第 '+(i+1)+' 次练习');
                localStorage.setItem('texeed-gpui-form-prototype-v1',JSON.stringify({step:0,draft:'',answers:[],saved:[],history,ended:false}))
            });
            await page.reload();
            const input=page.locator('input[name="text:step"]');
            const offset=()=>page.locator('#reading').evaluate(el=>el.scrollTop);
            const thumb=()=>page.locator('#reading').evaluate(el=>getComputedStyle(el).scrollbarColor);
            await page.waitForFunction(()=>!document.querySelector('#reading[data-scrolling]'));
            const idle=await thumb();
            assert.notEqual(idle,'auto');
            const marker=page.locator('[data-auto-scroll]');
            const mid={button:'middle'};
            await input.click(mid);
            assert.equal(await marker.count(),0);
            const origin=page.locator('#reading .message').first();
            await origin.click(mid);
            const box=await origin.boundingBox();
            await marker.waitFor({state:'visible'});
            const before=await offset();
            await page.mouse.move(box.x+box.width/2+8,box.y+box.height/2+8);
            await page.waitForTimeout(200);
            assert.equal(await offset(),before);
            await page.mouse.move(330,540);
            await page.waitForFunction(()=>document.querySelector('#reading').scrollTop>=380);
            assert.notEqual(await thumb(),idle);
            await page.screenshot({path:resolve(out,colorScheme+'.png')});
            await page.keyboard.press('Escape');
            const stop=await offset();
            assert.equal(await marker.count(),0);
            await page.waitForTimeout(220);
            assert.equal(await offset(),stop);
            await page.mouse.move(330,485);
            await page.mouse.down(mid);
            await page.mouse.move(330,185);
            await page.waitForFunction(pos=>document.querySelector('#reading').scrollTop<pos-85,stop);
            await page.mouse.up(mid);
            const released=await offset();
            assert.equal(await marker.count(),0);
            await page.waitForTimeout(210);
            assert.equal(await offset(),released);
            await page.waitForFunction(()=>!document.querySelector('#reading[data-scrolling]'));
            assert.equal(await thumb(),idle);
            const composer=page.locator('#chat textarea');
            const grip=page.locator('#composer-resize');
            const height=async()=>(await composer.boundingBox()).height;
            const stretch=async delta=>{
                const g=await grip.boundingBox();
                await page.mouse.move(g.x+82,g.y+2);
                await page.mouse.down();
                await page.mouse.move(g.x+82,g.y+2-delta,{steps:3});
                await page.mouse.up();
            };
            assert.equal(await height(),81);
            const draft='one\ntwo\nthree\nfour\nfive';
            await composer.fill(draft);
            assert.equal(await height(),81);
            assert(await composer.evaluate(el=>el.scrollHeight>el.clientHeight));
            await stretch(125);
            assert.equal(await height(),206);
            assert(await composer.evaluate(el=>document.activeElement===el));
            await page.screenshot({path:resolve(out,colorScheme+'-expanded.png')});
            await stretch(395);
            const max=await page.evaluate(()=>(document.body.clientHeight-document.querySelector('header').offsetHeight)*.65);
            assert(Math.abs(await height()-max)<1);
            await page.setViewportSize({width:990,height:460});
            await page.waitForFunction(()=>document.querySelector('#chat textarea').offsetHeight<=299);
            await stretch(-280);
            assert.equal(await height(),41);
            assert.equal(await composer.inputValue(),draft);
            await page.reload();
            assert.equal(await composer.inputValue(),draft);
            assert.equal(await height(),81);
            console.log(colorScheme,{before,stop,released,max});
            await context.close()
        }
    }finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1});
