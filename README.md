# imangoe

<img src="crates/app/resources/imangoe.svg" alt="imangoe's icon: a camera lens whose blades are a mango's colors, with a leaf on its rim" width="96" align="right">

A Windows desktop photo browser and viewer, written in Rust on GPUI, built
around a Sony a6700 workflow. It shows ARW raws and HIF files next to JPEG and
PNG in one place, like FastStone Image Viewer or XnView MP.

The app is in early development. It browses folders like a file explorer, with
a folder tree, thumbnails or a Details list, multi-selection and a menu bar.
Thumbnails show for all four formats, HIF included, and the Details list shows
each photo's dimensions and the date it was taken. A camera card shows up in
the folder tree when it's put in. A photo opens in a viewer that zooms, shows
the formats of a shot side by side, and changes the photo's colors in an edit
panel, with looks and sliders, crops it, and retouches it: removing what
shouldn't be there, blurring or pixelating it, or brightening part of it,
saving the result as a new JPEG.

The folder tree lists each folder's folders and then all its files, as a file
explorer does, not only photos; the thumbnails and Details list show photos
only. A folder's arrow expands or collapses it. Click a row to highlight it,
and, if it's in the folder shown, to select it there too. Double-click a
folder to open it and expand it, and a photo to open it in the viewer. Any
other file, such as a `.psd`, opens in the app Windows has for it, the way a
double-click in Explorer opens it, after a dialog asks first: it names the
app, or says that a program will run, or that Windows will ask which app to
use. The tree highlights the photo selected, wherever it shows it, so it
follows along as you move through the folder. Drag the line beside the tree
to make it wider or narrower. It keeps that width when the window is
maximized or resized, as Explorer's does, and narrows only in a window too
narrow for both it and the folder.

Double-click a photo, or press Enter, to open it in the viewer, fitted to the
window. It shows the camera's built-in preview at once, then a sharper picture
if the window needs one. Left and Right, or Page Up and Page Down, step through
the folder's photos, as do the mouse's back and forward buttons. Home and End
go to the first and last, and Esc goes back to the folder with the last photo
seen selected. The photos next to the one shown are prepared ahead, so a step
shows the next one at once, and holding an arrow key runs through the folder
without decoding the photos it passes. The mouse wheel zooms around the
pointer, a double-click switches between fitting the window and 100%, and
dragging moves a zoomed photo; Ctrl+0 fits, Ctrl+Alt+0 shows 100%, and + and -
zoom in and out. A touchpad's pinch and two-finger scroll zoom and pan too. F11
shows the photo alone on black, filling the screen, until F11 or Esc.

The viewer's toolbar shows how it steps, as three buttons in one, the one on in
the app's accent color: Photo steps through every photo, Shot from one name to
the next with the photo alone, and Side by side shows the photos of a name
together. Each is a click from the others, or Tab and Enter, and the viewer
stays the way it was left for the photos opened later. In a narrow window the buttons show their
icons alone.

S, or Formats Side by Side in the View menu, shows the photo with the folder's
other photos of the same name, such as the HIF the camera wrote with an ARW:
two side by side, more in a grid, each with its file name in a corner. They zoom
and pan together, so each shows the same part of the shot, and stepping goes
from one name to the next. S again goes back to stepping as before.

Shift+S, or Step by Shot in the View menu, steps from one name to the next with
the photo shown alone, so an ARW and its HIF are one step; Shift+S again, or
Step by Photo, steps photo by photo. Meanwhile the photo has its file name in
its top left corner, full screen too, and the toolbar names the format shown,
as `HIF`: its menu lists the photos of the name, and Up and Down go through
them, showing the one picked in the same place at the same zoom, to compare an
ARW and its HIF at 100%. Stepping by shot, alone or side by side, the place in
the status bar counts shots, as `3 / 120 shots`, and a step shows the next name
in the format you're on: the HIF after a HIF, or a name's other format when it
has no HIF, which the toolbar says, as `no HIF`, and the HIF again after that.
Delete…, Move to…, Copy to…, Copy Path and Show in Explorer then take every
format of the name, as they do side by side.

Del, or Delete… in the File menu or the toolbar, deletes the photo shown, after
asking. Side by side, or stepping by shot, the dialog lists every format of the
name, all ticked: Enter deletes the whole shot, or untick the ones to keep; a
format kept takes the place of the one deleted. The trash button by a format's
name deletes that one alone. The photos go to the Recycle Bin, where they can
be restored. The camera's card has no Recycle Bin, so for a card in a reader
the dialog says the photos will be deleted permanently, and its button reads
Delete Permanently. A photo Windows won't take into the Recycle Bin is left
where it is, and a second dialog asks about deleting it permanently. Photos
protected in the camera are read-only and are never deleted permanently. After
a delete the next photo shows, and the viewer closes once no photo is left.

E, or the sliders button on the viewer's toolbar, opens the edit panel beside
the photo, to change its colors: darker, warmer, greener, or another mood
altogether, and the looks in a strip under the photo. A rail of tools on the
photo's left has Crop and the retouch tools, below. Pick a look from 38, in
groups such as Everyday, Cinematic, Moody, Film, Black & white and Duotone, each
shown as a thumbnail of your photo; rest the pointer on one and the photo shows
it until the pointer moves off, and click to keep it. The mouse wheel scrolls
the strip sideways. Previous gives the last edit you made again, whole. The
look picked is at the top of the panel, where Amount sets how strong it is, up
to 150%. L, the strip's arrow or Edit > Show Looks folds the strip to a bar
naming the look, giving the photo more room, and Browse in the panel, or a
click on the look's thumbnail there, brings it back at that look. The strip
stays folded or open for the next time.

The Light sliders (Exposure, Contrast, Highlights, Shadows, Fade) and the Color
sliders (Temperature, Tint, Vibrance, Saturation) work on top of the look, so
trying another look keeps them. The photo follows each slider as it moves.
Double-click a slider, or its name, to put it back; Backslash shows the
original until pressed again, cropped and turned as the edit is and at the
same zoom, so you compare like with like, and Reset Edit clears everything.
While editing,
Ctrl+Z and Ctrl+Y step back and forth through the edit's own changes.

Drag the panel's left edge, which has a grip, to make it wider, with longer
sliders and a larger curve editor, or narrower, giving the photo the room;
double-click it for its usual width. It stays that wide for the next time. A
panel at least 316 pixels wide puts each slider on one line with its name and
value; a narrower one puts them above it.

More sections below open with a click, and stay open for the next photo. A
dot by a section's name shows it changes the photo, and closed, it says what
it changes, such as `Exposure +0.40 · Contrast +12`; its round arrow puts that
section alone back as it was, a step Ctrl+Z takes back. Right-click a section's
name to open it alone, open them all or close them all; Alt and a click opens
it alone too.

- Color mixer: pick one of eight colors, red to magenta, and shift its hue,
  saturation and luminance, as to make skies a deeper blue or greens softer.
- Palette: add up to three colors, and the photo's colors are pulled toward
  the nearest of them, by Pull; Mute takes the color out of what's far from
  all of them.
- Color grading: tint the shadows, midtones and highlights each with a hue
  and a strength, and move the split between them with Balance.
- Gradient map: two to four colors picked, dark to light, that the photo's
  light is mapped to, by Amount; Keep the photo's light takes only their
  color.
- Curves: drag the curve of all three channels, or of red, green or blue, over
  the photo's histogram. Click to add a point, drag it, and drag it off or
  double-click it to remove it.
- Effects: a vignette, darkening the corners or lightening them, with its Size
  and Feather, which shape a look's vignette too, and film grain, from fine to
  coarse. At Fit, grain looks as it will in the saved JPEG shown at that size.

To use an edit again on other photos, save it as a look: Save as Look… in the
File menu, or at the start of the last group of looks, My looks, asks for a
name. Your looks show there, newest first, and apply like the built-in ones,
Amount included. Right-click one to rename or delete it. They're kept with the
app's settings, so they're there next time.

To crop, press C, click the crop button on the rail, or choose Tools > Crop;
from the viewer, C opens the edit panel with it. The whole photo shows, with
the crop over it and what's outside dimmed: drag a corner's or a side's handle
to resize it, its middle to move it as it is, or outside it, even in the margin
around the photo, to draw a new one. Shift keeps the crop's shape and Alt
resizes it around its middle. Under the panel's header, the crop's settings
pick an aspect ratio it keeps, Free, Original (the photo's own), 1:1, 5:4,
7:5, 3:2, 4:3 or 16:9, remembered for next time, so a photo not cropped yet
starts at it, and its orientation, wider or taller, which X swaps; turn the
photo a quarter (Ctrl+[ and Ctrl+]) or mirror it, the crop turning with it;
and show its size in pixels. The crop always takes whole pixels, so a ratio
comes out exact. Enter, C, Done or a double-click inside the crop applies it;
Esc or Cancel takes back everything done since the tool opened, Undo and Redo
included. Meanwhile the rest of the panel and the looks wait, their sliders
taking no keys, the zoom stays at Fit, and the vignette hides, as it's
measured from the crop. Once applied, the photo shows cropped, the status
bar says its size, as `4128 × 2752 of 6192 × 4128`, and Ctrl+Z takes back what
the tool did in one step, named for it: Undo Crop, Undo Rotate or Undo Flip.
Rotate and flip work from the Tools menu outside the tool too. Full photo, in
the tool or the Tools menu, goes back to the whole photo, keeping how it's
turned; a ratio the whole photo isn't of, such as 16:9 for a 3:2 photo, gives
way to Original. Reset, in the tool, or Tools > Reset Crop puts the photo back
upright and uncropped too. Editing the whole shot,
every format is cropped alike. The crop is saved with the edit, but a look
saved doesn't keep it, nor does Previous: it stays with the photo it was made
for.

To retouch part of the photo, the rail has four more tools after Crop, each
also in the Tools menu, with a key of its own. The key works from the viewer
too, opening the edit panel first, and pressed again closes the tool:

- Lasso (Q): draw round what to retouch.
- Brush (B): paint over it, with a round brush whose circle follows the
  pointer. `[` and `]` make it smaller and larger, as its Size in the panel
  does.
- Wand (W): click a color, and the part of the photo of that color around the
  click is selected, or with Contiguous unticked, every part of the photo of
  that color. Tolerance says how far from the color clicked the colors taken
  may be.
- Heal (J): click a dust spot or a blemish, or paint over a line, and it's
  taken out at once, filled from around it, the brush as large as its Size.

Shift adds to what's selected and Alt takes away from it, with the Lasso and
the Wand; the Brush always adds, and takes away with Alt. Selection, in the
Lasso's and the Wand's settings, says what they do with no key held: New, a new
selection each time, as at first, Add, so lasso after lasso adds up, or
Subtract. Each tool keeps its own, and Shift and Alt still go over it, both
together making a new selection. A bar beside the selection says what to do
with it:

- Remove takes out what's there and fills it from the photo around it, by the
  tool's Fill with (below). It shimmers until the fill is in. Parts selected
  far apart, as several spots with Shift, are each filled on their own, one
  after the other, each showing as it's done, so each comes out as sharp as if
  removed alone; up to 12, the nearest filled together past that. Fill again,
  in the panel, fills it another way. Removing more than about 15% of the
  photo in one piece works, slowly, and comes out better in parts. Enter
  removes what's selected too.
- Blur blurs it, by its Amount.
- Pixelate makes it blocks of one color, by their Size.
- Adjust gives it Light & Color of its own, from Exposure to Saturation, on
  top of the edit's, to brighten a face or deepen a sky.

Each tool's settings in the panel say what its Remove fills with, Fill with,
which Settings > Editing has too:

- LaMa, an AI model that runs on your PC, with nothing sent anywhere. It makes
  out what's behind what's taken out, such as a railing, steps or a wall
  carried on behind a person, in a second or two for each part it fills. A
  large area comes out softer than the photo around it, as LaMa fills at 512
  pixels and the fill is enlarged. The Lasso, the Brush and the Wand fill with
  it to begin with.
- Built-in, a content-aware fill built into the app. It copies from around the
  hole what's most like its edge, keeping the photo's grain: best for
  textures, patterns and dust. A rough fill shows in a moment, then the full
  one, in a second or a few for a large area. Heal fills with it to begin
  with, as it takes a spot out at once, where LaMa takes a second or two
  whatever its size.

A Remove has its own Fill with, in its settings: switching it fills it again,
as a step Ctrl+Z takes back. With LaMa, Fill again goes through four ways of
showing it the hole, then back to the first. While a Remove fills again, its
last fill stays on screen under the shimmer. A change to a retouch fills again
only the Removes after it near enough to take from what it changed: one across
the photo keeps its fill. LaMa's model comes with the setup; where it's
missing, the menus say "LaMa (not installed)", and Remove fills with the
built-in fill, which a notification says once.

The panel's Feather softens the edge of the next retouch. Retouches go into
layers, listed in the panel's Layers section, the top one first, each with a
picture of its retouches' areas in the photo, its name, as Layer 1 until you
rename it, and what it holds, as `2 removes · 1 blur`. Each retouch goes into
the active layer, which is marked, its retouches listed under it, the newest
first; the first retouch makes Layer 1. The button in the Layers header makes
a new layer on top, active, for the retouches that follow, as a layer for dust
spots kept apart from one for people taken out; click a layer to make it
active. A layer's eye hides all its retouches, leaving the photo, and the
JPEG, as if they weren't there, while keeping them to show again; a retouch
made in a hidden layer shows it again. Its ⋯ button, or a right-click, renames
it, duplicates it, merges it into the layer under it, while neither is hidden,
selects its area, moves
it up or down, or deletes it with its retouches, and the round arrow by Layers
deletes them all. Drag a layer onto another to put it there. An empty layer
changes nothing, so it's no edit to save on its own; a layer stays when its
last retouch is deleted.

Click a retouch under its layer for its settings: its effect's, its own
Feather, Change to another effect that keeps its area, Select Area,
Duplicate, the copy just after it, and Delete. Rest the pointer on a retouch,
or a layer, to see its area tinted on the photo, with a tool open or not.

While the Lasso, the Brush or the Wand is open, each retouch of the active
layer has a pin on the photo, numbered as its row is, in the middle of its
area: click a pin to pick it, and rest the pointer on it to see its area. Heal
has none, so its clicks land on the spots next to those it took out. The
retouch picked has its pin in the accent and its area outlined. With a
retouch picked, the bar beside a selection also has Add to and Take from, with
its number: they add the selection to its area, or take it away, so a Blur
can be made to cover a little more, or a Remove a little less. Select Area
makes a retouch's area the selection, or a layer's all its retouches', to
retouch it again another way or to start from it.

Retouches are made a layer at a time, the bottom layer's first, each layer's
in the order they were made: a Remove fills from what those before it made.
Each retouch, and each change to one or to a layer, is a step of the edit that
Ctrl+Z takes back, as Undo Remove, Undo Blur Amount, Undo Add to Blur, Undo
Fill with Built-in, Undo New Layer, Undo Hide Layer, Undo Merge Down or Undo
Move Layer. Esc drops what's selected; pressed again, it closes the tool,
then leaves edit mode. Unlike Crop, the rest of the panel, the looks and the
zoom stay in use while a tool is open; hold Space and drag, or drag with the
middle button, to move a zoomed photo. Crop, or another retouch tool, drops a
selection not acted on.

Retouches are part of the edit. They show at any zoom and in any crop or
turn: they're made before the crop and the turn, so changing those never makes
them again. The JPEG saved, and Copy, have them at full size, and a fill not
finished yet is finished for them. Editing the whole shot, each format gets
the same retouches, each filled from its own pixels. Show Original hides them,
and Reset Edit clears them. Previous and saved looks leave them out, as
they're of one photo, and the looks' thumbnails don't show them yet.

Blurring or pixelating hides less than it seems: text under a light blur or
small blocks, such as a number plate or a name, can sometimes be read back. To
hide text for good, remove it, or pixelate it with large blocks.

The photo itself never changes. Save as JPEG… (Ctrl+S) saves the edit as a new
JPEG, named as `DSC01234 edit.jpg` unless you type another name, in the folder
under Save in: beside the photo the first time, then wherever you last saved.
Type a full path, or a folder's name, such as `Edits`, for a folder in the
photo's, or pick one with Browse…. The dialog shows the full path the JPEG
will have, and says if the folder is new, which saving makes, or why it can't
save there, such as a name already taken. On a network drive that's slow to
answer, it says it's still looking at the folder, and Save waits for it. A
folder in the photo's is remembered by its name, so the next shoot's edits go
to its own `Edits`; any other is remembered as it is, while it's there. The
JPEG is the photo at full size, retouched, turned and cropped as you chose, at
quality 95 with every colour detail kept, with its camera details, but for
where the camera found the subject once the photo is turned or cropped, and
never over a file that's there. A HIF's edit is worked out
from all 10 bits the camera recorded, so skies and shadows pushed hard stay
smooth rather than banding. A JPEG's or PNG's colour profile goes with its
edit. A PNG's transparent parts come out white. Ctrl+Z after editing
sends that JPEG to the Recycle Bin, and removes a folder the save made for it.
Copy, or Ctrl+C while editing, puts a JPEG
of the edit on the clipboard instead of the photo, ready to paste into a chat or
an editor. Esc, or Done, leaves the panel; if the edit hasn't been saved, it
asks first whether to save it, discard it, or keep editing. Saving leaves once
the JPEG is saved: if it can't be, the edit stays open to try again. The photo
is edited on its own and in the window, so stepping, switching the format,
side by side and full screen wait until you're done. An edit isn't kept with
the photo once you leave: save it, or use Previous to give it to the next one.

With an ARW and a HIF of one shot, E edits the photo that's open. To edit the
other, switch to it first, stepping by shot, or right-click its cell side by
side and choose Edit Photo: the panel's header names the file being edited. Edit Whole Shot (Shift+E, the right-click
menu, or the Whole shot button in the panel) edits every format of the name at
once, side by side, each graded alike; Save as JPEG… then asks for one name and
one folder, and saves a JPEG of each there, as `DSC01234 edit ARW.jpg` and
`DSC01234 edit HIF.jpg`, with a tick to leave one out, and one Ctrl+Z takes
them back. E and Shift+E
switch between the two without losing the edit; an edit saved of one format,
then switched to the whole shot, asks again on leaving, as the other format
has no JPEG of it yet. Copy in a cell's right-click menu copies the edit of
the photo in that cell.

Move by Format sorts a folder by file type: File > Move by Format > All
Photos… (Ctrl+Shift+M) takes every photo in the folder, and Selected Photos…
(Ctrl+M) the photos selected. It lists the formats it found,
ARW, HEIF, JPEG and PNG, each with the folder its photos go to: at first a
folder named after the extension, such as `ARW`, inside the folder shown, and
after that wherever they went last. Type a folder's name, a path inside the
folder, or a full path such as `D:\Photos\RAW`, or click Browse…; untick a
format to leave it where it is. Folders that aren't there yet are made. For a
photo whose name is taken where it goes, choose to skip it, keep both (the new
one gets a number, as `DSC00001 (2).ARW`), or replace the file that's there,
which goes to the Recycle Bin. A card has no Recycle Bin, so on a card nothing
is replaced and both files stay. Photos moved to another drive are copied,
checked, and only then removed from where they were; meanwhile no other
program can change or replace them, so what's removed is what was copied. A
photo protected in the camera is copied but left in place, as is a file whose
extra data the other drive can't keep, or that was given more meanwhile. A
link to a file isn't moved to another drive, so the file it leads to stays
where it is. The move runs with a progress bar and a
Cancel button, then says what moved where, with a button to open each folder,
and lists any photo that didn't move, and why.

Right-click a photo or folder for what can be done with it; it's selected
first, unless it's part of the selection already, and then the menu is for
everything selected. Right-click the space around them for the folder itself.
The same commands are in the File and Edit menus, with these keys, which work
on the selection in the folder and on the photo shown in the viewer:

- Copy (Ctrl+C) and Cut (Ctrl+X) put what's selected on the clipboard as
  files, as Explorer does: paste them into Explorer, attach them to a chat or
  an email at their own size, or paste them into another folder here with
  Paste (Ctrl+V). One photo copied on its own goes with its picture too, so
  it pastes into Paint or an editor as well; the picture is only made when
  one of them asks for it, so copying stays instant. Photos cut show faded
  until they're pasted, or something else is copied. Paste takes what was
  copied or cut in Explorer too: files of every kind, and folders with
  everything in them, as described below.
- Copy as JPEG (Ctrl+Shift+C) puts a JPEG of each photo selected on the
  clipboard, for sharing in a chat, where a raw file can't be shown and is
  often too large. A HIF's is made at quality 95, which takes a moment. An
  ARW's is made of the HIF the camera wrote with it when that's in the same
  folder: the JPEG the camera puts inside an ARW is compressed much harder,
  so the HIF's holds more of the picture, at about 7–8 MB rather than 3. The
  notification says when it's made from the HIF. Without the HIF, the ARW
  gives the camera's own full-size JPEG. Copied together, an ARW and its HIF
  give one JPEG. A JPEG or PNG goes as it is. Copying an ARW with Copy says
  so in its notification. Copy Path (Alt+Shift+C) copies the paths of what's
  selected, each in quotes, or the folder's.
- Rename… (F2) keeps the extension, and renames the photo's other formats,
  such as the HIF of an ARW, along with it, unless you untick them. A name
  the folder already has, or one Windows doesn't take, says so and renames
  nothing.
- Move to… and Copy to… take the photos selected to one folder: type it, or
  click Browse…, and next time it's there already. They work as Move by
  Format does, with the same choice for a name that's taken.
- Delete… (Del) asks before deleting the photos selected; folders selected
  stay. Afterwards the next photo is selected, so you can go Del, Enter, Del.
  Delete All Photos…, from the folder's menu, takes every photo in it.
- Show in Explorer opens Explorer with the selection selected, or on the
  folder. Properties (Alt+Enter) opens Windows' own Properties window, and
  Photo Details… (Ctrl+I) the camera, lens and exposure settings, with the
  file's size and dates.
- New Folder… (Ctrl+Shift+N) makes a folder in the one shown.

A paste copies what's on the clipboard into the folder shown, or moves it once
it was cut, as Explorer does: files of every kind, not only photos, and
folders with everything in them. What's there already is merged with, and
nothing is replaced. A file the same as one there, by its size and date, is
left as it is; a different file of the same name stays, and the new one goes
beside it with a number, as `DSC00001 (2).ARW`; a folder of the same name takes
in what the new one holds. So pasting a card's folder a second time copies
only the photos that are new. A folder moved on the same drive moves at once.
Otherwise its files are copied and checked, and for a move, removed from where
they were along with the folders that end up empty; a folder that still has
something in it stays, as does one whose new place couldn't be made. Links
aren't followed. The paste runs with a progress bar and a Cancel button, which
stops it while it's still counting the files too. If all went well it closes
and says so; otherwise its report says what didn't go as asked.

Drag photos or folders out of the window, onto Explorer, the desktop, a chat
or an editor, as from Explorer: a press on something selected drags the whole
selection, and on anything else drags it alone. The photo's thumbnail goes
under the pointer, with the number of items when there are several. Where
they're dropped decides what happens: Explorer moves them on the same drive
and copies them to another, with Ctrl and Shift choosing as they do there.
Nothing is deleted for a drag. A program that copies the files and asks for
the originals to be removed is left with them where they were, and a
notification says so. Once the drop is done, the folder is listed again.

Files and folders dragged into the window, from Explorer or from the app
itself, go where they're dropped: onto a folder's thumbnail or row, or a drive
or folder in the folder tree, which lights up, or anywhere else in the folder,
into the folder shown. As in Explorer, they move when they're on the same
drive and are copied from another, such as a card; Ctrl copies, Shift moves,
and the pointer says which, as `Move to Selects`. A folder can't go into
itself, and photos dropped on their own folder stay where they are. Hold a
drag near the top or bottom of the thumbnails, the list or the folder tree to
scroll it, or over a folder in the tree for a second to expand it. A drop runs
as a paste does.

Copy as JPEG, Delete and Save as JPEG show in the status bar while they work,
in the viewer too, as `Making JPEGs: 3 of 12 · DSC00274.HIF`, with a bar and a
Cancel button. Cancel stops once the photo being worked on is done: a
cancelled Copy as JPEG leaves the clipboard as it was, and a cancelled delete
leaves the photos it hadn't got to. Until it's done, the commands that change
files or the clipboard are greyed out, their keys too, and nothing drags out of
the window; browsing and viewing photos go on.

Undo (Ctrl+Z) takes back the last thing a file command did, and Redo (Ctrl+Y,
or Ctrl+Shift+Z) does it again. The Edit menu says what that is, as Undo Move,
and the folder's right-click menu has both. They go back through the last
hundred actions, in whichever folder they were done: renames, new folders,
deletes to the Recycle Bin, Move by Format, Move to…, Copy to…, pastes, drops
and edits saved as JPEGs. Photos deleted come back from the Recycle Bin,
photos moved go back where they were under their old names, the folders a
move made go once they're empty again, and copies and saved JPEGs go to the
Recycle Bin. What comes back into the folder shown is selected; in the
viewer, Del then Ctrl+Z shows the photo just deleted again. Nothing is undone
over anything: a file of the same name there now, a copy changed since it was
made, a photo moved or renamed that has changed since or is another file of
its name, a folder with something new in it, or a photo no longer in the
Recycle Bin stays as it is, and the notification names it with the reason,
along with what was undone. An undo runs in the status bar as a delete does,
with Cancel, and what it hadn't got to can be undone next.

A card has no Recycle Bin, so undoing a copy onto one asks before deleting the
copies for good, saying where the originals stay. Only copies whose originals
are still there, unchanged, are deleted: one whose original has gone is the
last of it, so it stays, and the notification says so. Undoing a JPEG saved on
a card asks the same way. With the card taken out, undoing something on it
waits until it's back, and with another card in its place, until the one the
files were on is back, also when the card is changed while the question is
asked. A photo deleted again with Redo goes only if it's still
the one that came back. A delete for good can't be undone, nor can Cut, Copy,
Copy as JPEG or Copy Path, which change no files, and the history lasts until
the app closes.

View > Sort by sorts by name, date modified, size or type, either way, in
either view. Thumbnails sit in tiles of the camera's 3:2 shape, which its
landscapes fill; View > Square Thumbnails makes the tiles square, as in
Explorer, so portraits show as large as landscapes, and View > 3:2 Thumbnails
goes back. The slider on the toolbar makes the thumbnails larger or smaller,
and so does the mouse wheel over them with Ctrl held, as in Explorer, or two
fingers on a touchpad. In the viewer, right-click a photo for the same file
commands, along with Fit to Window, 100%, Edit Photo, Edit Whole Shot, Crop,
Formats Side by Side, Full Screen and Close Photo; Cut and Paste are the
folder's.
Copy, Copy as JPEG, Rename…, Properties and Photo Details… act on the photo
under the pointer, side by side too. Delete…, Move to…, Copy to…, Copy Path
and Show in Explorer act on the photo shown, or side by side or stepping by
shot, on every format of its name. Ctrl+C there copies the photo shown, with
its picture.

`AGENTS.md` describes the goal, the layout and the conventions.

## Build and run

On Windows, with the Rust MSVC toolchain and the Windows SDK installed. Every
dependency is Rust, so there are no C libraries to install:

```powershell
cargo run -p imangoe
```

For an optimized build, run `cargo build -p imangoe --release`. The
executable is `target\release\imangoe.exe`. Debug builds optimize the code
that decodes and makes pictures too, so photos show nearly as quickly there.

Remove's LaMa needs its model, 106 MB, which isn't in the repository. `just
models` downloads it into `models`, checking it's the right file; builds run
from `target` find it there, and the setup takes it from there. Without it,
Remove fills with the built-in fill.

With [just](https://just.systems) installed, `just dev` builds and runs the
debug build and `just release` the optimized one, from a Windows terminal or
from WSL. Either way the app is built and opens on Windows: from WSL, the
`justfile` calls Windows' cargo through `cmd.exe`. `just clean` deletes the
build artifacts, as `cargo clean` does. `just local-deploy` installs the app,
and `just installer` makes its setup: see [Install](#install).

Given a photo, a folder or a drive, the app opens there: a folder in the
browser, and a photo in the viewer, with its folder behind it, as in
`imangoe.exe D:\Photos\DSC00001.ARW`, or from a Windows terminal
`cargo run -p imangoe -- D:\Photos`. A relative path is taken from the folder
the command is run in. Given a file that isn't a photo, or a path where
nothing is, it opens where it would have with nothing given and says why.
Given a photo its folder doesn't show, as a hidden one while hidden files
are off, it opens the folder and says why the photo isn't open.

The app's icon is drawn in `crates/app/resources/imangoe.svg`. The build puts
`imangoe.ico`, beside it, into the executable, which gives the window, the
taskbar and Explorer the icon. After changing the SVG, `just icon` (or
`cargo run -p imangoe-icon`) draws it into the ICO again, at each size
Windows shows icons at, from 16 to 256 pixels, and into the pictures the
installer shows in the corner of its pages and down the left of its last one,
in `setup` beside it, at each size the installer takes. Explorer may keep
showing the old icon for an executable it has seen until its icon cache is
refreshed, with `ie4uinit.exe -show`.

Settings (Ctrl+,) picks the theme: light or dark as Windows is, or always one
of them, and the dark theme: One Dark Pro, after Atom's One Dark, or Black.
One Dark Pro's accent, the color of what's selected and of buttons and
sliders, is One Dark's blue to begin with: pick another of 16, or any color
in the color picker beside them. On Windows 11 the title bar takes the theme's
colors too. Its Editing page picks what each retouch tool's Remove fills
with.

Settings, what each retouch tool fills with among them, are kept in
`%APPDATA%\imangoe\settings.json`, along with how the
browser was left: the view, the sort order, the thumbnail size and shape and
the folder tree's width, so it opens the same way next time, whether the
viewer shows formats side by side or steps by shot, the edit panel's width
and whether the looks show under the photo, where Move by Format last moved
each format, and the folders Move to… and Copy to… last used. The looks you
save in the edit panel are kept there too. With several windows of the app
open, each saves only what was changed in it, so a look saved in one isn't
lost when another saves, and the setting changed last is the one kept; a
window shows what the others changed the next time it's opened. Thumbnails
are kept in `%LOCALAPPDATA%\imangoe\thumbnails`, up to 1 GB, so folders shown
before show theirs at once; deleting that folder is safe. Help > Keyboard
Shortcuts lists the keys.

## Install

imangoe installs for you alone, without asking for an administrator, in
`%LOCALAPPDATA%\Programs\imangoe`, from a setup made with
[Inno Setup](https://jrsoftware.org/isinfo.php) 7. The app needs nothing but
Windows: Microsoft's C runtime, which Rust stands on, is built into it.
Install Inno Setup once:

```powershell
winget install --id JRSoftware.InnoSetup.7 --exact
```

Then download LaMa's model, once, and build the app and install it, from a
Windows terminal or WSL:

```bash
just models
just local-deploy
```

It builds the optimized build, makes its setup and opens it. The first time,
the setup asks where to install the app; after that, it installs over it, in
the same folder, with the options ticked as they were, and your settings and
looks stay as they are. Run it again after a change to install the new build
the same way: once nothing needs building, the setup opens in seconds. If the
installed imangoe is open, `just local-deploy` stops and says so, for you to
close it first; builds started with `just dev` or `just release` don't count.
Opened by hand while imangoe is open, the setup offers to close it. Installed
apps, in Windows' Settings, shows the version with the commit it was built
from, as `0.1.0+fd72137`, ending in `-dirty` when the build had changes not
committed yet. `just installer` makes the setup without opening it,
compressed to about 104 MB, most of it LaMa's model, as
`target\installer\imangoe-setup.exe`, to install on another PC. Both stop
before making the setup without the model, saying to run `just models`.

The setup's options:

- A desktop shortcut, off at first. The Start menu entry is always made, and
  the Run box (Win+R) finds `imangoe`.
- Open with, on at first: Explorer offers imangoe in Open with for ARW, HIF,
  HEIF, HEIC, JPEG and PNG photos, one at a time, and it opens the photo in
  the viewer, with its folder behind it. Settings > Apps > Default apps lists
  imangoe, where you can make it the app that opens them on a double-click;
  the setup never makes it the default itself.
- Browse with imangoe, on at first: on a folder, in a folder's empty space,
  and on a drive, such as a camera's card, it opens the app there. On Windows
  11 it's under Show more options.
- On the last page, Launch imangoe, and Pin imangoe to the taskbar, which is
  ticked for a first install only. With that ticked, the app asks Windows to
  pin it as it opens, then or the next time it starts, and Windows asks you;
  Help > Pin to Taskbar does the same at any time. Windows takes the request
  on a build from 2026 or later, and only from the installed app: on an
  earlier build the setup leaves the tick out, and the menu item is greyed
  out there, in builds that aren't installed, and once the app is pinned.
  Nothing can ask Windows to pin the app to Start: right-click it in Start's
  list of apps instead.

An option unticked when installing again removes what it added the time
before.

Each time the app is opened, from Start, Explorer or the Run box, it opens a
window of its own, beside any already open. Their settings combine: each
window saves only what was changed in it, as said above.

LaMa's model is installed beside the app, in `models`, with its licence:
LaMa, by Samsung Research, is under the Apache License 2.0, as are the ONNX
export and the fp16 weights the app ships (`installer\lama-license.txt` says
where each comes from).

To uninstall, use Settings > Apps > Installed apps. That removes the app, LaMa's
model, its shortcuts, what it added to Explorer, its thumbnails and the JPEGs
Copy as JPEG left to paste; other apps' file types stay as they were. Your settings
and looks, in `%APPDATA%\imangoe`, stay for an install to come: delete that
folder to remove them too.

## Layout

- `crates/core` (`imangoe-core`): everything that isn't UI, such as image
  formats, metadata and file operations. It builds and tests in WSL as well as
  on Windows.
- `crates/app` (`imangoe`): the desktop app, built on GPUI Kit.
- `tools/icon` (`imangoe-icon`): draws the app's icon from its SVG into the
  ICO the executable takes and the pictures the installer shows.
- `installer`: the setup's Inno Setup script, the PowerShell scripts `just
  local-deploy` and `just installer` make the setup with and `just models`
  downloads LaMa's model with, and LaMa's licence.
- `models`: LaMa's model, as `just models` downloads it, which git ignores.
- `tools/fill-compare`: a developer tool that compares the built-in fill with
  LaMa, as the app runs it, and with MI-GAN, on photos of your own.

## The former command-line tool

This repository started as `rawexporter`, a command-line tool that extracted
the camera's own full-size JPEG from ARW files, without RAW development or
recompression. The tool has been removed. Its extraction code is in
`crates/core/src/export.rs` and will return as an action in the app. Commit
`5d779f1` is the last one that includes the tool.
