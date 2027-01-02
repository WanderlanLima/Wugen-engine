#!/bin/bash
# confere.sh m0..m4 (mapas) | l0..l12 (lutadores)
Q=$1; export U=https://github.com/WanderlanLima/Wugen-conteudo/releases/download/catalogo F=$PWD/saida B=$PWD
mkdir -p saida; chmod +x raiz/rugen; export LC_ALL=C.UTF-8 RUST_LOG=info
for w in 1 2 3; do mkdir -p w$w/chars w$w/stages; cp -r raiz/motif raiz/data w$w/; cp -r raiz/reference w$w/ 2>/dev/null
  printf '[camera]\nzoom_out = 0.6\nzoom_in = 0.7\nphone_view = true\n' > w$w/rugen.toml; cp -r reference/mugen-1.1b1/chars/kfm w$w/chars/ 2>/dev/null; done
mapa() {
  w=w$SLOT; id=$1; f=$2; rm -rf $w/stages/* $w/stages3d $w/cache; curl -sSfL --retry 3 -o $w/stages/$id.rgs $U/$f || { echo "$id baixar" >> $F/falhas.txt; return; }
  (cd $w; RUGEN_HARNESS_FAST=5 RUGEN_HARNESS_SHOTS=330,720,1560,1585 timeout 240 xvfb-run -a -s "-screen 0 1280x720x24" $B/raiz/rugen play kfm kfm --stage $id --root $PWD --window 1000x450 --frames 1600 --script "s*5,.*330,L*380,R*850,U*30" --script2 "s*5,.*330,L*380,R*850,U*30" --shot "$F/$id.png" > "$F/$id.log" 2>&1; echo "saiu $?" >> "$F/$id.log")
  for p in "$F/$id"*.png; do convert "$p" -resize 500x -quality 80 "${p%.png}.jpg"; rm -f "$p"; done
}
luta() {
  w=w$SLOT; id=$1; f=$2; rm -rf $w/chars/* $w/cache; curl -sSfL --retry 3 -o $w/chars/$id.rgc $U/$f || { echo "$id baixar" >> $F/falhas.txt; return; }
  (cd $w; timeout 200 $B/raiz/rugen moves $id --root $PWD > "$F/$id.golpes" 2> "$F/$id.glog"; echo "saiu $?" >> "$F/$id.glog"
   timeout 90 $B/raiz/rugen check $id --root $PWD > "$F/$id.check" 2>&1
   RUGEN_HARNESS_FAST=5 RUGEN_HARNESS_SHOTS=150,500,900,1400,1900 timeout 240 xvfb-run -a -s "-screen 0 1280x720x24" $B/raiz/rugen play $id $id --watch --ai 6 --seed 7 --root $PWD --window 1000x450 --frames 2000 --shot "$F/$id.png" > "$F/$id.log" 2>&1; echo "saiu $?" >> "$F/$id.log")
  for p in "$F/$id"*.png; do convert "$p" -resize 400x -quality 75 "${p%.png}.jpg"; rm -f "$p"; done
}
export -f mapa luta; n=${Q:1}
if [ ${Q:0:1} = x ]; then grep -P '^(Broly|GokuBlack|GokuSSG|Kaido|Mai|MasterHand|Valkyrie|Yugi|Lancelot|Luckyman)\t' lutadores.txt | xargs -P 3 -L 1 --process-slot-var=S0 bash -c 'SLOT=$((S0+1)) luta "$@"' _
elif [ ${Q:0:1} = m ]; then for w in 1 2 3; do cp -r raiz/kfm w$w/chars/; done
  awk -v n=$n 'NR%5==n' mapas.txt | xargs -P 3 -L 1 --process-slot-var=S0 bash -c 'SLOT=$((S0+1)) mapa "$@"' _
else awk -v n=$n 'NR%13==n' lutadores.txt | xargs -P 3 -L 1 --process-slot-var=S0 bash -c 'SLOT=$((S0+1)) luta "$@"' _; fi
ls saida | wc -l; cat saida/falhas.txt 2>/dev/null; true
