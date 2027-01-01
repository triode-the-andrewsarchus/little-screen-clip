# Images, layers and fonts

In the image studio, drag to pan and scroll to zoom. **1:1** shows image pixels at actual size. **Reset** returns to the starting view. Choose **Save As** on the desktop when you want a separate copy. Compare these tools with [Photos](../File%20Manager/photos-user.md), which works across a whole folder.

## Image studio

Try **Crop**, position the selection, and check its edges. **Deskew** straightens a slanted image. Use **Flip/Rotate** for orientation changes. **Markup** adds visible annotations and **Redact** covers an area. **Pick Color** samples a pixel. **Resize** changes the dimensions, while **Convert** chooses the output format. OCR, barcode reading and background removal can need desktop helpers or installed models.

![Image studio in Files](screen:viewer-raster)

## AI character cards

Files recognizes embedded profiles in PNG text chunks and supported WebP EXIF comments. Regular images and unreadable profiles keep the usual image preview. Try **Full art** to see the portrait without the foil effect. Move over the card to tilt it.

Use **Dialogue** to compare greetings, **Lorebook** for world entries and **JSON** to inspect stored fields. Text and prompts remain inert. **Image Studio** opens the picture for editing. Keep the original card because image exports may remove metadata.

![Character card in Files](screen:viewer-character-card)

## Layered artwork

The large image is the saved composite. Choose **Top patch**, then **Hidden tint** in the source layer list. Inspect the layer properties to see why a source layer may contribute nothing to the saved picture. Check the color profile and pixel dimensions before making a flattened copy.

![Layered artwork in Files](screen:viewer-layers)

## Camera RAW

Compare the [RAW strip](strip:raw) with Picture Studio. Files tries the embedded picture first. If it’s missing, the strip can develop a smaller preview in the background. The Photos grid and unfocused Canvas cards still rely on embedded pictures. Open the file or double-click its Canvas card to develop the sensor data. Color, framing and dimensions can differ from the camera preview.

Open **Metadata** and find the synthetic camera name. With ExifTool installed, look for the four-star rating in the separate **XMP sidecar** group. Files checks both `photo.xmp` and `photo.dng.xmp`, including uppercase `.XMP`. Sidecar information stays separate from embedded EXIF, IPTC and XMP. Adjustment settings in a sidecar don’t change the developed pixels.

Save edits to a new image to keep the sensor file intact. Very large sensors can open at half size. Check **RAW development** in Metadata for that notice.

![Camera RAW in Files](screen:viewer-raw)

## Print and technical drawings

Open a drawing to zoom into its display copy and inspect the document records below. The preview uses the first PDF-compatible page of an Illustrator file, the saved image or an import of a CorelDRAW drawing, or a rendered PostScript or metafile drawing. Font substitution and unsupported effects can change the result. If a renderer is unavailable, check the record list for details.

![Illustrator first page](screen:viewer-illustrator)

![CorelDRAW import](screen:viewer-coreldraw)

![Encapsulated PostScript bounds](screen:viewer-eps)

![Enhanced Metafile records](screen:viewer-emf)

![Windows Metafile records](screen:viewer-wmf)

![Binary CGM picture](screen:viewer-cgm)

## Saved artwork

Affinity previews use the thumbnail referenced by the current save. For a Pixelmator folder package, click **Open folder** to browse its members or click the preview to inspect the artwork.

In **Layers**, toggle a layer to see the effect on the canvas. Use **Saved preview** to compare with the original, **Layer preview** to return to your changes and **Reset visibility** to restore the saved choices. These controls leave the file untouched. The layer preview can approximate text, effects and blending. Files marks a partial preview when it can’t read individual layers.

![Affinity thumbnail](screen:viewer-affinity)

![Pixelmator Pro records](screen:viewer-pixelmator-pro)

![Pixelmator Classic preview](screen:viewer-pixelmator)

## Film and animation

Use the DPX records to check bit depth, timecode, transfer characteristic and film edge code. The display copy has no film grading LUT. Use the original frame for color work.

![DPX test bars and film metadata](screen:viewer-film)

HEIC and HEIF sequences have a playback control and frame slider. Try pausing during a seek. The strip repeats a short opening window, while the viewer can load later frames. A still cover is separate from the timed track.

![HEVC image sequence](screen:viewer-heics)

![Variable-rate HEIF sequence](screen:viewer-heifs)

A dotLottie package can contain several animations. Switch between **beacon** and **signal** and drag the frame slider to compare them. The preview plays vector shapes. If it says **Raster layers omitted**, some images are missing from the preview.

![Choose a dotLottie animation](screen:viewer-animation)

The experimental Procreate Dreams inspector looks for embedded images. A picture may be source media or an older save. This example is a synthetic container for checking a split image. Movie playback, layers and the edit timeline are unavailable.

![Embedded PNG demonstration](screen:viewer-dreams)

## BPG, JPEG XR and HD Photo

Use **Fit** to see the entire preview. The dimensions in the record list describe the saved image, even when Files scales the preview down. A BPG animation opens at its first frame.

![Inspect a BPG image](screen:viewer-bpg)

Check **Pixel format** and **Orientation** before comparing JPEG XR and HD Photo images. High dynamic range samples are shown as a standard dynamic range preview. If the decoder is missing, the details below the header explain why there is no picture.

![Inspect a JPEG XR image](screen:viewer-jxr)

![Inspect an HD Photo image](screen:viewer-wdp)

## SVG graphics

Use the zoom and size controls to check the aspect ratio. The source contains vector shapes. When exporting a raster version, choose the pixel dimensions for the intended destination. A large zoom percentage on a small sample describes the current view.

![SVG graphics in Files](screen:viewer-svg)

## Compressed images

The sample is a small JPEG XL image with contrasting panels. Compare the encoded file size with the width and height in pixels, then inspect a boundary at **1:1**. Switching output format can change size, transparency or color handling.

![Compressed images in Files](screen:viewer-codecs)

## Font specimen

Adjust the specimen size. Compare the digits, punctuation and similar letter shapes at the size you plan to use. Check the character range for coverage. Viewing the specimen leaves the font uninstalled.

![Font specimen in Files](screen:viewer-fonts)

Choose **Names and license** to see the designer, version and license text supplied by the font. For collections, change **Face** to check another style. **OpenType layout** groups substitution and positioning features by tag. For example, look for `liga` for standard ligatures and `kern` for kerning. The sample draws individual glyphs.

Open **Container** in a web font to inspect the optional XML and a hexadecimal preview of private data. For an icon font, the specimen starts with symbols the font contains.

## Bitmap fonts

Click a glyph to add it to your sample. In a Windows font library, choose a size to compare the pixels at different resolutions.

![Bitmap font in Files](screen:viewer-bitmap-font)

## Font metrics

An advance is the distance to move before drawing the next character. Click a bar to find its record, or filter for `KPX` to see how much a pair changes that distance. Negative adjustments bring the letters closer. Metrics files contain measurements only. Open a matching Type 1 font to see the shapes.

![Glyph advances and kerning in Files](screen:viewer-font-metrics)

Double-click a font card on a Canvas to use its viewer. In Files, select two fonts and choose **Compare** to check decoded fields or inspect byte differences.
