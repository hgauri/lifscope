const $=id=>document.getElementById(id), slides=[['lambda-scan','Lambda scan · Two dyes'],['channels','Channels · Detector overlay'],['volume','3D view · Capsule stack'],['time-series','Time series · Dye uptake'],['unmixing','Unmixing · Dye separation'],['beads','Beads · Diffusion analysis']]
const views=[
['Spectra','Compare emission spectra','Draw a region around each bead to see where its emission peaks. In this sample, the two dyes peak at 442.9 and 552.9 nm.','M2 18C6 18 6 5 10 5S14 18 22 18M2 21h20'],
['Channels','See both detectors at once','Set each detector’s display range independently. Overlay the channels or place them side by side while keeping the recorded counts intact.','M16 12a7 7 0 1 1-14 0 7 7 0 0 1 14 0M22 12a7 7 0 1 1-14 0 7 7 0 0 1 14 0'],
['3D stacks','Look inside a z-stack','Rotate the sample and clip away planes to inspect the capsules. LifScope uses the recorded pixel size and plane spacing to preserve their proportions.','M2 7l10-5 10 5-10 5zM2 12l10 5 10-5M2 17l10 5 10-5'],
['Time series','Follow dye uptake','Compare intensity over time in two regions and fit exponential curves to estimate the half-time of each change.','M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M12 6v6l4 2'],
['Unmixing','Separate overlapping dyes','Use reference spectra from selected regions, a CSV file or the scan itself to estimate how much each dye contributes to every pixel.','M3 6h4c5 0 5 12 10 12h4M3 18h4c5 0 5-12 10-12h4M18 3l3 3-3 3m0 6 3 3-3 3'],
['Beads','Track individual beads','Identify round objects and follow them across frames. Compare radial profiles and estimate how quickly dye diffuses into each bead.','M12 7a4 4 0 1 1-8 0 4 4 0 0 1 8 0M22 15a5 5 0 1 1-10 0 5 5 0 0 1 10 0M8 18a3 3 0 1 1-6 0 3 3 0 1 1 6 0']]
let i=0
views.forEach(([name,,,path],n)=>{
 let b=document.createElement('button')
 b.innerHTML='<svg aria-hidden="true" viewBox="0 0 24 24"><path d="'+path+'"/></svg>'+name
 b.onclick=()=>select(n)
 $('tabs').append(b)
})
function select(n){
 i=(n+6)%6
 const [file,label]=slides[i]
 Array.from($('tabs').children).forEach((b,j)=>b.setAttribute('aria-pressed',j===i))
 $('shot').src=$('large').src=file+'.png'
 $('shot').alt=$('large').alt=$('title').textContent=label
 $('caption').textContent='Sample data · '+views[i][0]
 $('headline').textContent=views[i][1]
 $('description').textContent=views[i][2]
 $('count').textContent=(i+1)+' / 6'
}
select(0)
$('prev').onclick=()=>select(i-1)
$('next').onclick=()=>select(i+1)
$('expand').onclick=$('enlarge').onclick=()=>$('zoom').showModal()
$('closeZoom').onclick=()=>$('zoom').close()
document.onkeydown=e=>{
 if($('zoom').open||$('gallery').contains(e.target)){
 if(['ArrowLeft','ArrowRight'].includes(e.key)){select(i+(e.key==='ArrowRight'?1:-1));if($('tabs').contains(e.target))$('tabs').children[i].focus()}
 }}
const ctx=document.querySelector('canvas').getContext('2d')
let seed=112
function random(){seed=seed*16807%2147483647;return seed/2147483647}
const colors=['#9984ff','#35cfff','#41ffb4','#ffc647','#ff5d61']
const cells=[]
for(let a=0;a<340;a++){
 const x=random()*940+30,y=random()*940+30,r=21+random()*86
 if(cells.every(c=>Math.hypot(c.x-x,c.y-y)>.89*(c.r+r)))cells.push({x,y,r,angle:random()*6,band:random()*4})
}
const layers=colors.map((color,k)=>{
 const layer=document.createElement('canvas')
 layer.width=layer.height=1000
 const p=layer.getContext('2d')
 p.fillStyle=color
 for(let j=0;j<55000;j++){p.globalAlpha=random()*.25;p.fillRect(random()*1000,random()*1000,2,2)}
 p.globalCompositeOperation='lighter'
 for(const {x,y,r,angle,band} of cells){
 p.save();p.translate(x,y);p.rotate(angle);p.scale(1,.62+random()*.45)
 const strength=.15+.8*Math.exp(-((k-band)**2)/1.8)
 for(let j=0;j<r*r*1.05;j++){
 let t=random()*6.283,edge=1+.1*Math.sin(3*t+angle)+.075*Math.cos(5*t)+.025*Math.sin(11*t)
 let d=(random()<.48?.94+random()*.12:Math.sqrt(random()))*r*edge
 let s=.6+random()*2.4
 p.globalAlpha=strength*random()*.78
 p.fillRect(d*Math.cos(t),d*Math.sin(t),s,s)
 }
 p.restore()
 }
 return layer
})
let spread=1, frame,merged=false
function draw(){
 ctx.setTransform(2,0,0,2,0,0)
 ctx.clearRect(0,0,720,550)
 const light=document.body.classList.contains('light')
 for(let k=4;k>=0;k--){
 const y=268+(k-2)*75*spread
 ctx.save()
 ctx.transform(.308,-.096,.226,.116,54,y-10)
 ctx.fillStyle='#050e1b'
 ctx.globalAlpha=k===4?1:.55*spread
 ctx.fillRect(0,0,1000,1000)
 ctx.globalAlpha=.8
 ctx.globalCompositeOperation='screen'
 ctx.drawImage(layers[k],0,0)
 ctx.globalCompositeOperation='source-over'
 ctx.lineWidth=3
 ctx.strokeStyle=colors[k]
 ctx.globalAlpha=.78*(k===0?1:spread)
 ctx.strokeRect(0,0,1000,1000)
 ctx.restore()
 ctx.globalAlpha=spread
 ctx.strokeStyle=light?'#62727c':'#758192'
 ctx.lineWidth=.9
 ctx.beginPath();ctx.moveTo(593,y+10);ctx.lineTo(innerWidth<600?608:618,y+10);ctx.stroke()
 ctx.fillStyle=light?'#253648':colors[k]
 ctx.font=innerWidth<600?'24px Plex, sans-serif':'16px Plex, sans-serif'
 ctx.fillText(450+k*50+' nm',innerWidth<600?615:628,y+15)
 ctx.globalAlpha=1
 }
}
draw()
document.fonts.ready.then(draw);window.addEventListener('resize',draw)
$('theme').setAttribute('aria-pressed',true)
$('theme').onclick=()=>{$('theme').setAttribute('aria-pressed',!document.body.classList.toggle('light'));draw()}
$('merge').onclick=e=>{
 merged=!merged
 $('merge').setAttribute('aria-pressed',merged)
 $('merge').querySelector('span').textContent=merged?'Split bands':'Merge bands'
 cancelAnimationFrame(frame)
 const start=performance.now(),from=spread,to=merged?0:1
 function tick(now){
 let t=Math.min(1,(now-start)/280)
 spread=to+(from-to)*(1-t)**3
 draw()
 if(t<1)frame=requestAnimationFrame(tick)
 }
 if(!e.detail||matchMedia('(prefers-reduced-motion:reduce)').matches){spread=to;draw()}else frame=requestAnimationFrame(tick)
}

