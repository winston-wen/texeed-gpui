function imagePreview(imageBox){
 let large,width,height
const viewport=imageBox.querySelector('section')

let zoom=1,autoFit=true
function resizeImage(n,fit=false){
 autoFit=fit
 zoom=fit?n:Math.max(.05,Math.min(8,n))
 large.setAttribute('width',width*zoom)
 large.setAttribute('height',height*zoom)
 imageBox.querySelector('output').value=Math.round(100*zoom)+'%'
}
const fitImage=()=>resizeImage(Math.min(1,(viewport.offsetWidth-2)/width,(viewport.offsetHeight-2)/height),true)
new ResizeObserver(()=>{if(imageBox.open&&autoFit)fitImage()}).observe(viewport)
const bar=imageBox.querySelector('strong')
bar.onpointerdown=e=>{
 if(e.button)return
 const rect=imageBox.getBoundingClientRect(),dx=e.clientX-rect.x,dy=e.clientY-rect.y
 bar.setPointerCapture(e.pointerId)
 bar.onpointermove=ev=>{
  imageBox.style.margin='0'
  imageBox.style.left=Math.max(0,Math.min(innerWidth-rect.width,ev.clientX-dx))+'px'
  imageBox.style.top=Math.max(0,Math.min(innerHeight-rect.height,ev.clientY-dy))+'px'
 }
 bar.onlostpointercapture=()=>{bar.onpointermove=null}
}
function open(image,title,w,h){
 large=image;width=w;height=h
 imageBox.setAttribute('aria-label',title)
 imageBox.querySelector('strong').textContent=title
 viewport.replaceChildren(image)
 imageBox.removeAttribute('style')
 imageBox.showModal();fitImage();imageBox.querySelector('nav button:last-child').focus()
}
imageBox.onkeydown=e=>{
 if(!['-','+','='].includes(e.key))return
 e.preventDefault();resizeImage(e.key==='-'?zoom/1.25:zoom*1.25)
}
imageBox.querySelector('nav').onclick=e=>{
 switch(e.target.textContent){
 case '−':resizeImage(zoom/1.25);break
 case '+':resizeImage(zoom*1.25);break
 case '适应':fitImage();break
 case '100%':resizeImage(1);break
 case '关闭':imageBox.close();break
 }
}
return open
}
