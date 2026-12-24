# Starting values for the palettes

Drafts for [#1035](https://github.com/stropdev/strop/issues/1035), not final: the theme tests decide. The plates are from Sanzo Wada's *A Dictionary of Color Combinations*, using the RGB conversions in the [open dataset](https://github.com/mattdesl/dictionary-of-colour-combinations) (not measurements of the print).

| Theme | Plate | Colours |
|---|---|---|
| Copper | 263 | Burnt Sienna `#ae5224`, Pinkish Cinnamon `#eeb480`, Turquoise Green `#b5decc`, Slate Color `#34454c` |
| Alder (working name) | 268 | Raw Sienna `#bb7125`, Light Brown Drab `#b59392`, Nile Blue `#bce4e5`, Deep Slate Olive `#253122` |
| Copper Light | 343 | Burnt Sienna `#ae5224`, Ivory Buff `#ebd3a2`, Deep Grayish Olive `#635a3a`, Vandar Poel's Blue `#064f6e` |

The leaf green of strings is not in plates 263 or 343. The maintainer chose it so that copper is the only warm ink in code.

Known gaps:
- Copper's `#968f85` is 3.2:1 on a selection, 3.3:1 on a pair and 3.8:1 on the preview plane.
- Copper's accent is 4.46:1 on a selection and 4.49:1 on a pair.
- Copper Light's selection is 1.42:1 against the page (the test wants 1.45), and its accent on it is 3.99:1.
- Copper Light's string green was picked by contrast (at least 5.2:1 on every plane) and has not been seen on screen. `palette-343.svg` still shows the earlier olive.
- The comment greys of Copper Light and Alder have not been lowered to match Copper's.

## Copper

```rust
pub const COPPER: Theme = Theme {
    bg: Backgrounds {
        base: hex(0x201e1c),
        surface: hex(0x2a2826),
        raised: hex(0x35322f),
        cursorline: hex(0x262422),
        selection: hex(0x32434a),
        preview: hex(0x43332a),
        flash: hex(0x685329),
        pair: hex(0x2f4440),
        diff_add: hex(0x243530),
        diff_del: hex(0x3f2a24),
        diff_add_strong: hex(0x2f4f45),
        diff_del_strong: hex(0x663527),
    },
    fg: Foregrounds {
        text: hex(0xefebe3),
        secondary: hex(0xd0cabf),
        muted: hex(0x968f85),
        faint: hex(0x625d57),
        guide: hex(0x403d39),
        on_accent: hex(0x1f130b),
    },
    accent: hex(0xe8985f),
    mode: Modes {
        insert: hex(0xb5decc),
        visual: hex(0xa9c3cf),
        replace: hex(0xe98f77),
        pending: hex(0xeeb480),
        terminal: hex(0x8fc7c4),
    },
    diag: Diagnostics {
        error: hex(0xef9584),
        warning: hex(0xeeb480),
        info: hex(0xa9c3cf),
        hint: hex(0xb5decc),
    },
    diff: Diffs {
        add: hex(0xa4d3bd),
        del: hex(0xf0a08c),
        change: hex(0xa9c3cf),
    },
    syn: Syntax {
        keyword: hex(0xa9c3cf),
        function: hex(0xefebe3),
        r#type: hex(0xb5decc),
        string: hex(0xb9cf9b),
        number: hex(0xb9cf9b),
        constant: hex(0xb9cf9b),
        attribute: hex(0xd0cabf),
        operator: hex(0xd0cabf),
        punctuation: hex(0xd0cabf),
        comment: hex(0x968f85),
        variable: hex(0xefebe3),
        property: hex(0xefebe3),
        namespace: hex(0xd0cabf),
        heading: hex(0xefebe3),
        link: hex(0xa9c3cf),
        code: hex(0xb9cf9b),
    },
    ansi16: [
        hex(0x2b2926),
        hex(0xef9584),
        hex(0xa4d3bd),
        hex(0xeeb480),
        hex(0xa9c3cf),
        hex(0xc9b2c4),
        hex(0x8fc7c4),
        hex(0xcfc9bd),
        hex(0x7b766e),
        hex(0xf09c8c),
        hex(0xb5decc),
        hex(0xf3c79c),
        hex(0xbcd2dc),
        hex(0xd7c4d3),
        hex(0xa6d6d3),
        hex(0xf3efe7),
    ],
};
```

## Copper Light

```rust
pub const COPPER_LIGHT: Theme = Theme {
    bg: Backgrounds {
        base: hex(0xf7f4ed),
        surface: hex(0xefebe1),
        raised: hex(0xe2ddd1),
        cursorline: hex(0xf1ede4),
        selection: hex(0xe6cc97),
        preview: hex(0xf5e5d5),
        flash: hex(0xe9be6c),
        pair: hex(0xcfe0dc),
        diff_add: hex(0xe0ebdf),
        diff_del: hex(0xf4dfda),
        diff_add_strong: hex(0xbbd8c4),
        diff_del_strong: hex(0xeebcb4),
    },
    fg: Foregrounds {
        text: hex(0x1d2320),
        secondary: hex(0x424943),
        muted: hex(0x4e5448),
        faint: hex(0xa39f96),
        guide: hex(0xd9d5ca),
        on_accent: hex(0xffffff),
    },
    accent: hex(0x9a4a1e),
    mode: Modes {
        insert: hex(0x28583f),
        visual: hex(0x064f6e),
        replace: hex(0x8f2e25),
        pending: hex(0x60470c),
        terminal: hex(0x14546a),
    },
    diag: Diagnostics {
        error: hex(0x8f2e25),
        warning: hex(0x60470c),
        info: hex(0x064f6e),
        hint: hex(0x35533a),
    },
    diff: Diffs {
        add: hex(0x28583f),
        del: hex(0x8f2e25),
        change: hex(0x064f6e),
    },
    syn: Syntax {
        keyword: hex(0x064f6e),
        function: hex(0x1d2320),
        r#type: hex(0x0d5c74),
        string: hex(0x3d5626),
        number: hex(0x3d5626),
        constant: hex(0x3d5626),
        attribute: hex(0x424943),
        operator: hex(0x424943),
        punctuation: hex(0x424943),
        comment: hex(0x4e5448),
        variable: hex(0x1d2320),
        property: hex(0x1d2320),
        namespace: hex(0x424943),
        heading: hex(0x1d2320),
        link: hex(0x064f6e),
        code: hex(0x3d5626),
    },
    ansi16: [
        hex(0x1d2320),
        hex(0xa33a30),
        hex(0x2f6548),
        hex(0x6f5312),
        hex(0x064f6e),
        hex(0x57448a),
        hex(0x1f5f73),
        hex(0xd8d3c6),
        hex(0x7f857d),
        hex(0xb24a40),
        hex(0x3f7459),
        hex(0x85671f),
        hex(0x2b6a87),
        hex(0x6d5c98),
        hex(0x377487),
        hex(0xffffff),
    ],
};
```

## Alder

```rust
pub const ALDER: Theme = Theme {
    bg: Backgrounds {
        base: hex(0x1a2019),
        surface: hex(0x232b21),
        raised: hex(0x2f382c),
        cursorline: hex(0x20271e),
        selection: hex(0x34423b),
        preview: hex(0x3d3320),
        flash: hex(0x5f4a22),
        pair: hex(0x2c3f37),
        diff_add: hex(0x213527),
        diff_del: hex(0x3d2a24),
        diff_add_strong: hex(0x2f5238),
        diff_del_strong: hex(0x66382a),
    },
    fg: Foregrounds {
        text: hex(0xece9dc),
        secondary: hex(0xc9cbba),
        muted: hex(0xb2b6a3),
        faint: hex(0x5f6856),
        guide: hex(0x37402f),
        on_accent: hex(0x1c1206),
    },
    accent: hex(0xe29a52),
    mode: Modes {
        insert: hex(0xbce4e5),
        visual: hex(0xd3b2b1),
        replace: hex(0xe58f78),
        pending: hex(0xe0b25e),
        terminal: hex(0xbce4e5),
    },
    diag: Diagnostics {
        error: hex(0xf0998a),
        warning: hex(0xe0b25e),
        info: hex(0xbce4e5),
        hint: hex(0xb4cf86),
    },
    diff: Diffs {
        add: hex(0xb4cf86),
        del: hex(0xf0a596),
        change: hex(0xbce4e5),
    },
    syn: Syntax {
        keyword: hex(0xdcab9f),
        function: hex(0xece9dc),
        r#type: hex(0xbce4e5),
        string: hex(0xb4cf86),
        number: hex(0xb4cf86),
        constant: hex(0xb4cf86),
        attribute: hex(0xc9cbba),
        operator: hex(0xc9cbba),
        punctuation: hex(0xc9cbba),
        comment: hex(0xb2b6a3),
        variable: hex(0xece9dc),
        property: hex(0xece9dc),
        namespace: hex(0xc9cbba),
        heading: hex(0xece9dc),
        link: hex(0xbce4e5),
        code: hex(0xb4cf86),
    },
    ansi16: [
        hex(0x20271e),
        hex(0xea8a76),
        hex(0xb3c49d),
        hex(0xe0b25e),
        hex(0x9cc7d0),
        hex(0xd3b2b1),
        hex(0xbce4e5),
        hex(0xc5c7b6),
        hex(0x7a8270),
        hex(0xf0a190),
        hex(0xc4d3b0),
        hex(0xeac683),
        hex(0xb4d8df),
        hex(0xe0c8c7),
        hex(0xd0eeee),
        hex(0xf2f0e6),
    ],
};
```
