# Maps and models

Look for the scale, coordinate system and source summary before measuring anything. The web examples use small local files and run without downloads. If prompted to fetch map assets, choose **Not now**.

## Routes and maps

Open [Maps](../Workbench/maps-user.md) in Workbench to explore without a file. On Earth, **Antenna coverage** opens the [radio planner](../Workbench/radio-user.md#antenna-coverage).

Choose **Coastal track** and select a position. Compare the point’s latitude, longitude, supplied elevation and time with the distance along the track. The example has two recorded segments. A gap between them means part of the route is unknown. Use **Fit map** to return to all three shapes. Try **2D Map**, **3D Globe** and the automatic transition. **Layers** controls the overlays. Desktop basemaps and terrain are managed in **Assets & Licenses**.

![Routes and maps in Files](screen:viewer-maps)

## Orbital tracks

Use **Fit trajectory** to find the imported path. Read the UTC time at the bottom and the distance scale beside the scene. The bodies are drawn large enough to see. Toggle constellations or small-body groups to reduce clutter. Catalog detail depends on installed offline assets. See [trajectory imports](../examples/diagrams/README-user.md).

![Orbital tracks in Files](screen:viewer-orbits)

## 3D meshes

Drag to orbit, right- or middle-drag to pan and scroll to zoom. Turn off **Auto-Rotate** to study a fixed angle. The sample is made from two triangles. Rotate it edge-on and compare what you see with the reported depth. **Reset view** restores the camera.

![3D meshes in Files](screen:viewer-mesh)

## OpenSCAD

Try a wider flange. Drag **diameter**, choose a different pattern under **holes**, then turn **collar** off. The previous mesh stays visible while Files rebuilds the preview. **Reset values** restores the supplied dimensions without moving the camera. Changes stay in this viewer.

![OpenSCAD flange with adjustable parameters](screen:viewer-openscad)

Open **Outline** to see which files supplied the model. Files checks the project first, then uses the bundled MCAD library for matching scripts. Reopen the model to pick up a new local copy. Parameter edits in the open viewer keep using the same files.

**Outline** lists definitions and local files. Choose a definition to jump to its line in **Source**. The source tab always shows the original script. A missing renderer or a script error can leave only this source view. Keep referenced files beneath the script folder. Network resources and system-wide libraries are unavailable in the preview.

## Published drawings

Open a DWF or DWFx package and choose an available sheet or model preview. Search the records to find its section and declared resources. A sheet can have geometry without a saved image. Zoom enlarges the stored image.

![Published drawing with two sheets](screen:viewer-dwf)

## Buildings and scenes

Choose a **Storey** to isolate one floor. Select **Whole building** to see where it fits. Use the details to check which project and schema the model came from.

![An IFC building with two storeys](screen:viewer-ifc)

For a USD package, use **Part** to isolate geometry. The preview shows static surfaces. Animated motion, subdivision and complex materials can look different in the authoring tool.

![A packaged USD scene](screen:viewer-usdz)

## Survey scans

Choose a scan and switch between **RGB**, **Elevation** and **Intensity** when available. Compare the overlap between scans by returning to the full set. The dots are a sample. Zooming into an empty patch cannot establish that nothing was measured there.

![E57 scan selection](screen:viewer-e57)

## Camera reconstruction

The wireframes show approximate camera positions and viewing directions. Select a camera, then toggle **Hide cameras** to see the sparse points alone. Keep the matching **cameras**, **images** and **points3D** files together in either text or binary form. The viewer uses the saved poses without opening the photographs.

![COLMAP camera positions around the sparse point cloud](screen:viewer-colmap)

## Material definitions

The material library opens as text. Each **newmtl** line starts another material. Compare the three **Kd** values for Jade and Amber to see how the red, green and blue components differ. A material file describes surfaces. You need the companion model to see where they are used.

![Material definitions in Files](screen:viewer-materials)

## World map

Drag the map to pan and scroll to zoom. Read the X and Z coordinates as you move between regions. **Fit map** brings the available area back into view. Blank areas can simply be outside the region files included with a world.

![World map in Files](screen:viewer-minecraft)

## G-code toolpaths

Move **Progress** to step through the path. Choose a segment to locate its program line and read the position and feed rate. Compare rapid travel, feed and extrusion. The viewer draws program coordinates from an assumed starting position. It does not run machine commands or check physical clearances.

![G-code toolpaths in Files](screen:viewer-toolpath)

## Print settings and layers

Compare this 3MF with the [OpenSCAD flange](#openscad). The saved mesh keeps its shape when you change the script preview. Expand **3MF details** to see the example printer, material, layer height and time estimate.

![3MF assembly and plate details](screen:viewer-print-package)

For a sliced resin job, drag **Layer** to see the mask at that height. Return to the overview to compare it with the saved thumbnail. The reader uses one exposure plane for Photon files. Protected CTB layers may only have an overview.

![Resin layer masks and exposure settings](screen:viewer-resin)

## Embroidery

Compare the stitch count with the design’s physical width and height. Look at the spacing along the stem and then at the dense petal edges. A stitch is a step in the path, so two designs of the same size can have very different counts.

![Embroidery in Files](screen:viewer-embroidery)

## Scene previews

Use the [Gaussian scene strip](strip:gaussian) to recognize a reconstructed scene. On a desktop with a compatible GPU, open the scene, drag to orbit, right- or middle-drag to pan and scroll to zoom. Reset the view if the subject leaves the frame. The example below uses the browser row for the GPU scene.

![Gaussian scene file strip](strip:gaussian)
