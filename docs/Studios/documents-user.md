# Documents and reading

Open a document to move beyond the pages or lines visible in its strip. Editing and export commands apply to the desktop session. The examples use read-only files.

## Text editor

Use **Find** on the desktop to jump to a crossing number in the sample schedule. Edit one line and check the surrounding lines before saving. **Save** updates the source and **Save As** creates a separate file. **Copy source** takes the text itself.

![Text editor in Files](screen:viewer-text)

## Markdown

Open **Preview** and choose **Rendered**. In the harbor guide, expand **YAML metadata** to see the title and tags. Switch from **Outbound** to **Return** to see where to board. Click **departures** in the opening paragraph to jump to the timetable. Use **Back to document** or **Alt+Left** to return to your reading position.

![Markdown in Files](screen:viewer-markdown)

Choose **Source** to compare the markup with the rendered page. **Find** (**Ctrl+F**) searches the source, including text inside collapsed sections. **Wrap** and **Lines** apply to this view. On the desktop, use **Edit text** to change a task or departure time. Save before checking the result in **Preview**, which shows the last saved version.

### Reading Hugo pages

Open a page inside its site folder so the preview can find other pages under `content/`. Dashed links stay in the viewer. A link can point to a heading, another file or a section with an `_index.md`.

Keep images beside the document, in a subfolder or in the site's `static/` or `assets/` folder. A leading slash in an image path refers to the site root. For example, `![Pier](/photos/pier.jpg)` can display `static/photos/pier.jpg`. When you open a search result, Files limits linked files and images to the current results. Archive previews keep linked files and images closed.

The preview understands common shortcodes such as `tabs`, `hint`, `details` and `figure`. You can expand details, switch tabs and reveal spoilers. It does not run Hugo templates, load a theme or execute scripts. Remote images show a label. Check **Source** for unsupported markup and use your site build to check the published layout.

## PDF pages

Choose a page thumbnail or open the table of contents with **T** on the desktop. Scroll to zoom and hold **Space** while dragging to pan. Drag across selectable text or right-click an image to copy it. Scanned or graphics-only pages may need OCR. Check the selected page before rotating or removing it.

![PDF pages in Files](screen:viewer-pdf)

## Office documents

Use the page rail to check the converted document, especially page breaks and wide tables. The desktop uses available conversion helpers and may fall back to a text or Markdown preview. Check the source in its authoring application before relying on exact pagination.

![Office documents in Files](screen:viewer-office)

## Handwritten notes

Click a thumbnail to move between the eleven example pages. Scroll into a stroke, drag to pan and choose **Fit** to see the whole sheet. The page count describes sheets in the saved notebook.

![Handwritten notes in Files](screen:viewer-handwriting)

## Ebooks

Choose a chapter in the contents, then change **Text size**. The text reflows in the available space. Use **Next chapter** and **Prev** to move through the book without depending on fixed page numbers.

![Ebooks in Files](screen:viewer-books)

## Email

Read the sender, recipients, subject and body under **Message**. Switch to **Attachments** and select each item to see its content type and decoded size. A text attachment can be read here. This example opens a saved message without contacting a mail server.

![Email in Files](screen:viewer-email)

## Calendar and agenda

Choose an event in **Agenda**. Read the start time together with its time basis. The example mixes UTC, local and date-only entries. An exclusive end is the first instant outside the event, so an all-day entry ending the next morning lasts one day.

![Calendar and agenda in Files](screen:viewer-calendar)
