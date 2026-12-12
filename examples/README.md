# Examples

The SimpleChess pieces are editable `.strok` files with generated SVG previews.

<p align="center">
  <a href="chess-pieces/pawn.strok"><img src="chess-pieces/pawn.svg" alt="Pawn" width="72"></a>
  <a href="chess-pieces/knight.strok"><img src="chess-pieces/knight.svg" alt="Knight" width="72"></a>
  <a href="chess-pieces/bishop.strok"><img src="chess-pieces/bishop.svg" alt="Bishop" width="72"></a>
  <a href="chess-pieces/rook.strok"><img src="chess-pieces/rook.svg" alt="Rook" width="72"></a>
  <a href="chess-pieces/queen.strok"><img src="chess-pieces/queen.svg" alt="Queen" width="72"></a>
  <a href="chess-pieces/king.strok"><img src="chess-pieces/king.svg" alt="King" width="72"></a>
</p>

## Animation

[Kelp](animation/kelp.strok) uses a pinned wave to bend each blade in the current.
Render its four-second loop as a sequence of PNG frames.

```sh
strok -f examples/animation/kelp.strok animate --frames-dir /tmp/kelp
```
