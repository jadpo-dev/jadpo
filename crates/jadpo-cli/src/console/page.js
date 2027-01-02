(function(){
var stamp=document.body.dataset.stamp,live=document.getElementById("live"),busy=false;
function pad(n){return String(n).padStart(2,"0")}
// Each instant in the reader's own zone: the time alone when it was today.
function times(){
document.querySelectorAll("time[datetime]").forEach(function(t){
var d=new Date(t.getAttribute("datetime"));if(isNaN(d))return;
var clock=pad(d.getHours())+":"+pad(d.getMinutes())+":"+pad(d.getSeconds());
var day=d.getFullYear()+"-"+pad(d.getMonth()+1)+"-"+pad(d.getDate());
var today=new Date().toDateString()===d.toDateString();
t.textContent=t.hasAttribute("data-short")?(today?clock:day):(day+" "+clock);
t.title=d.toString();
});
}
function say(word,gone){if(live.textContent!==word)live.textContent=word;live.classList.toggle("gone",!!gone)}
document.addEventListener("click",function(e){
var b=e.target.closest("button[data-copy]");if(!b)return;
navigator.clipboard.writeText(b.dataset.copy).then(function(){
var was=b.textContent;if(was==="Copied")return;b.textContent="Copied";setTimeout(function(){b.textContent=was},1500);
},function(){b.textContent="Copy failed"});
});
// A reader at the top of a list sees what is new as it comes; one who has
// scrolled, chosen or selected something is left where they are.
function reading(view){
var s=getSelection();
return scrollY>40||view.contains(document.activeElement)||(s&&!s.isCollapsed)||view.querySelector("details[open]");
}
function draw(next){
var page=new DOMParser().parseFromString(next,"text/html"),pages=document.getElementById("pages"),view=document.getElementById("view");
var counts=page.getElementById("pages"),shown=page.getElementById("view");
if(!counts||!shown)return;
if(!pages.contains(document.activeElement)){var at=pages.scrollLeft;pages.innerHTML=counts.innerHTML;pages.scrollLeft=at}
document.querySelector(".bar .facts").textContent=page.querySelector(".bar .facts").textContent;
if(view.hasAttribute("data-follows")){
if(reading(view))return;
view.innerHTML=shown.innerHTML;
times();
}
stamp=page.body.dataset.stamp;
}
function look(){
if(busy||document.hidden)return;
busy=true;
fetch("/state.json",{cache:"no-store"}).then(function(r){return r.json()}).then(function(now){
say("● live");
if(now.stamp===stamp)return;
return fetch(location.href,{cache:"no-store"}).then(function(r){return r.text()}).then(draw);
}).catch(function(){say("jadpo dev has stopped; this is how it was",true)}).then(function(){busy=false});
}
times();
var here=document.querySelector("#pages [aria-current]");
if(here)here.scrollIntoView({block:"nearest",inline:"nearest"});
look();
setInterval(look,2000);
document.addEventListener("visibilitychange",look);
})();
