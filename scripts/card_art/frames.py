from PIL import Image
import art,os
"""The game's nine frames, into motif/cards/ (needs Pillow and google-chrome)."""
R=os.path.join(os.path.dirname(os.path.abspath(__file__)),"../../motif/cards")
for n in art.ALL:
    d=f'{R}/{n}'; os.makedirs(d,exist_ok=True)
    art.shot('/tmp/x.png',750,1248,art.clip(art.ALL[n]()+art.common({}))).resize((500,832),Image.LANCZOS).save(d+'/frame.webp',lossless=True,quality=100,method=6)
