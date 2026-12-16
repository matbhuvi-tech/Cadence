"""Create a local, portable listening page beside the staged audio."""
import csv
import html
import json
from pathlib import Path
import sys

root = Path(sys.argv[1])
tracks = json.loads((root/'input.json').read_text())
files = {(t['title'],t['album']): t['file'] for t in tracks}
assert len(files) == len(tracks)
page = ["""<!doctype html><meta charset="utf-8"><title>Cadence · Interlude review</title>
<style>
body{max-width:880px;margin:32px auto;padding:0 20px;background:#11161b;color:#eef2f6;font:16px system-ui}
header{position:sticky;top:0;background:#11161b;padding:12px 0}article{border-top:1px solid #455460;padding:20px 0}
button{font:inherit;background:#203044;color:white;border:0;border-radius:8px;padding:9px;margin:4px;text-align:left;cursor:pointer}
button:hover,button.active{background:#136452}small{display:block;color:#cad6e2}audio{width:100%}
</style><h1>Instrumental interlude review</h1>
<p>Play the seed and each method’s closest passage from another album. Times are in seconds. Blend + year favours matches within 15 years. Release years carry full weight when original years are unavailable.
Listen for singing and for similar rhythm, instruments and arrangement.</p>
<header><audio controls id="player"></audio><div id="current"></div></header>
<script>
const player=document.querySelector('audio');
document.addEventListener('click',e=>{
 const b=e.target.closest('button');if(!b)return;
 document.querySelectorAll('button').forEach(x=>x.classList.toggle('active',x===b));
 const [a,z]=b.dataset.time.split('-').map(Number);
 player.pause();player.src='audio/'+encodeURIComponent(b.dataset.file);
 player.onloadedmetadata=()=>{player.currentTime=a;player.play()};
 player.ontimeupdate=()=>{if(player.currentTime>=z)player.pause()};
 document.getElementById('current').textContent=b.innerText;
});
</script>"""]


def button(label,title,album,span):
    f = html.escape(files[title,album],quote=True)
    return (f'<button data-file="{f}" data-time="{html.escape(span)}">'
            f'{html.escape(label)} · {html.escape(title)}<small>'
            f'{html.escape(album)} · {html.escape(span)} s</small></button>')


with (root/'interlude_comparison.csv').open(encoding='utf-8-sig') as f:
    groups = {}
    for row in list(csv.reader(f))[1:]:
        if row[4]=='1':
            groups.setdefault((row[0],row[1],row[2],row[9]),[]).append(button(f"{row[3]} · {row[10]} ({row[12]})",*row[5:8]))
for seed,matches in groups.items():
    page.append('<article>'+button('Seed · '+seed[3],*seed[:3])+'<br>'+''.join(matches)+'</article>')
(root/'listen.html').write_text(''.join(page),encoding='utf-8')

