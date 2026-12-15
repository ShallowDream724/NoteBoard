# cpui-icons

The icon set of [CPUI](https://cpui.io): line icons on a 24 × 24 grid, stroked 2 units wide with round caps and joins.

The icons are plain geometry, so they work with any renderer, not only CPUI. The crate has no dependencies and supports `no_std`.

```toml
[dependencies]
cpui-icons = "0.3.0"
```

## Geometry

Each icon is a list of lines, circles and arcs in grid units:

```rust
use cpui_icons::{IconName, Shape};

for shape in &IconName::Folder.shapes() {
    match shape {
        Shape::Line { from, to } => println!("line from {from:?} to {to:?}"),
        Shape::Circle { center, radius } => println!("circle at {center:?}, radius {radius}"),
        Shape::Arc { center, radius, start, end } => {
            println!("arc at {center:?}, radius {radius}, from {start}° to {end}°")
        }
    }
}
```

Scale the coordinates by `size / GRID` and stroke with a width of `STROKE_WIDTH` grid units.

## SVG

With the `std` feature, enabled by default, an icon can be written as SVG. The strokes take the current text color:

```rust
use cpui_icons::IconName;

let svg = IconName::Search.to_svg();
assert!(svg.starts_with("<svg"));
```

## Names and search

`IconName::ALL` lists every icon. `name()` returns the name as written in code, `keywords()` returns English words that describe the icon, for search, and `category()` returns its `Category`, such as arrows, files, media or devices. `Category::ALL` lists the categories in display order.

Browse the icons at [cpui.io/icons](https://cpui.io/icons/).

## License

Licensed under the [Apache License 2.0](https://github.com/DEEIX-AI/cpui/blob/main/LICENSE).
