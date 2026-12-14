# Map files

A map is a plain text walkability grid:

```
fucklol-map 1
cell 64
size <width> <height>
<height rows, each exactly <width> characters: '.' walkable, '#' blocked>
```

Exactly three header lines, single spaces, then exactly `height` rows. The version must be 1 and the cell size 64. Row 0 is the first row after the header and covers y from 0 to 64; column 0 is the leftmost character and covers x from 0 to 64. `\n` or `\r\n` line endings, trailing newline optional, any other extra line is an error. Width and height are 1 to 256. At least one cell must be walkable. A cell covers `[x0, x0+64) × [y0, y0+64)`: a point exactly on a border belongs to the cell on its positive side, except the grid's far edge, which belongs to the last cell.

The Unity export writes this format; the server reads it, `sim-core` only parses text.
