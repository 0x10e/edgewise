# The film

Half a minute about Edgewise, made by two scripts. The bar and its panels are painted by the program itself (`edgewise --render`); the windows with files and the
previews are pictures of real ones with made-up files; the music is made from sines and noise.

    cargo build -p smooth-shell --release
    pip install pillow numpy imageio-ffmpeg
    python film/film.py film.mp4              the whole film, a few minutes
    python film/film.py stills.png 8.2 16     single moments, side by side

The pictures of windows are `target/film/files-0.png` to `files-5.png` (a search being typed) and `peek-0.png` to `peek-2.png` (three previews).
