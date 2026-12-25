# Native Mermaid flowchart editing

Flowcharts now use an interactive vector canvas backed by the existing Merman
parser and SVG renderer. Select rendered nodes or edges, edit ordinary labels,
add box/rounded/decision nodes, and connect a source node to another node.
Layout remains source-driven and automatic; the editor does not invent stored
coordinates for Mermaid.

Deletion is available only when reparse proves that it preserves other content.
Connected nodes, compound declarations, ambiguous parallel relationships,
indexed-style retargeting and rich/shared labels remain source-only. Other
Mermaid families retain their highlighted source/live preview workflow.
