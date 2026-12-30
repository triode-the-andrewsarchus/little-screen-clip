import os
from gi.repository import Gegl, Gimp, Gio


def emit(block):
    view = memoryview(block)
    while view:
        written = os.write(1, view)
        if not written:
            raise OSError('XCF output closed')
        view = view[written:]


image = Gimp.file_load(Gimp.RunMode.NONINTERACTIVE, Gio.File.new_for_path('/input.xcf'))
if image is None:
    raise RuntimeError('GIMP could not load the XCF document')
if any(layer.get_visible() for layer in image.get_layers()):
    canvas = image.merge_visible_layers(Gimp.MergeType.CLIP_TO_IMAGE)
else:
    if image.get_base_type() != Gimp.ImageBaseType.RGB:
        image.convert_rgb()
    canvas = Gimp.Layer.new(image, 'Render canvas', image.get_width(), image.get_height(), Gimp.ImageType.RGBA_IMAGE, 100, Gimp.LayerMode.NORMAL)
    image.insert_layer(canvas, None, 0)
    canvas.fill(Gimp.FillType.TRANSPARENT)
if image.get_base_type() != Gimp.ImageBaseType.RGB:
    image.convert_rgb()
if image.get_precision() != Gimp.Precision.U8_NON_LINEAR:
    image.convert_precision(Gimp.Precision.U8_NON_LINEAR)
image.convert_color_profile(Gimp.ColorProfile.new_rgb_srgb(), Gimp.ColorRenderingIntent.RELATIVE_COLORIMETRIC, True)
width = int(os.environ.get('LITTLE_CLIP_XCF_WIDTH', image.get_width()))
height = int(os.environ.get('LITTLE_CLIP_XCF_HEIGHT', image.get_height()))
if (width, height) != (image.get_width(), image.get_height()):
    image.scale(width, height)

# Read the merged drawable in canvas coordinates. GEGL fills the area outside
# a smaller, offset drawable with transparent black. Bound PyGObject copies.
_, x0, y0 = canvas.get_offsets()
buffer = canvas.get_buffer()
emit(b'LSCXCF01' + width.to_bytes(4, 'big') + height.to_bytes(4, 'big'))
for y in range(0, height, 32):
    rows = min(32, height - y)
    rect = Gegl.Rectangle.new(-x0, y - y0, width, rows)
    block = bytes(buffer.get(rect, 1.0, "R'G'B'A u8", Gegl.AbyssPolicy.NONE))
    if len(block) != width * rows * 4:
        raise RuntimeError('Invalid XCF render block')
    emit(block)
del buffer
image.delete()
emit(b'LSCXCF01_END')
