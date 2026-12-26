#![forbid(unsafe_code)]

use loom_compiler::{
    Options, compile,
    libraries::{Libraries, Library},
};

#[test]
fn omitted_parameters_mean_zero_arguments() {
    let lib = Library::from_json(r#"{"name":"skin","functions":[{"name":"account","kind":"source"}]}"#).unwrap();
    assert_eq!(lib.functions[0].arity(), 0..=0);
    for value in ["false", "0", "{}", "null"] {
        let json = format!(r#"{{"name":"skin","functions":[{{"name":"account","parameters":{value}}}]}}"#);
        assert!(Library::from_json(&json).is_err());
    }
}

#[test]
fn swift_wire_format() {
    let libraries = Libraries::standard();
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: true,
        pixels: false,
    };
    let cases = [
        ("Text(\"Hi\")\n", "4c4f4f4d0400020002486900000000000103000100000501000000000700"),
        ("VStack {}\n", "4c4f4f4d04000100000000000001000000000000000700"),
        ("state x = -7\nText(str(x))\n", "4c4f4f4d040002000178000101030d00010201000901010001030001000100000000000700"),
        (
            "state x = [a: 1, b: true]\nText(str(x.a))\n",
            "4c4f4f4d0600040001780161016201020203000101080003020200010301000302090101000103000100010000000000070000",
        ),
        (
            "state x = false\nToggle(\"x\", $x)\n",
            "4c4f4f4d0400020001780001010100000002030001000005010008000125020001000100000700",
        ),
        (
            "state x = \"\"\nText(x).onTap { x = \"done\" }\n",
            "4c4f4f4d04000300017804646f6e650001010500000201010001000502010100000101030002000100230300000000000700",
        ),
        (
            "Text(\"Hi\").pixelSnap(false).hitThrough()\n",
            "4c4f4f4d0600030002486909706978656c536e617001010200000000000103000300000501fc0001e200020000000008000200",
        ),
        ("Text(\"Hi\").busy(true)\n", "4c4f4f4d09000200024869000000000000010300020000050103040200000000070000"),
        (
            "state t = 1\nText(formatDate(t))\n",
            "4c4f4f4d0700020001740000010103020001020100093901000103000100010000000000070000",
        ),
        (
            "state x = 1\nText(str(x > 0 && x < 3))\n",
            "4c4f4f4d0a000200017800000101030200010801000003000609120b0701000003060607090101000103000100010000000000070000",
        ),
        (
            "import text\nstate s = \"\"\nText(str(text.measure(s)))\n",
            "4c4f4f4d0400030001730c746578742e6d65617375726500010105000102010301000d00010901010001030001000100000000000700",
        ),
        (
            "Text(\"a\")\nText(\"b\")\n",
            "4c4f4f4d0400030001610162000000000003030001000005010003000100000502000000000200010200000700",
        ),
        ("Text(\"😀\")\n", "4c4f4f4d0400020004f09f988000000000000103000100000501000000000700"),
        (
            "Text(\"ok\").onAppear { emit(\"shown\") }\n",
            "4c4f4f4d090003000573686f776e026f6b0000000000010104010001030002000005020b070000000000070000",
        ),
        (
            "inline for x, i in [\"a\",\"b\"] { Text(x + str(i)) }\n",
            "4c4f4f4d04000300026130026231000000000003030001000005010003000100000502000000000200010200000700",
        ),
        (
            "inline for r in [[xs: [1,2]],[xs: [3]]] { inline for x in r.xs { Text(str(x)) } }\n",
            "4c4f4f4d04000400013101320133000000000004030001000005010003000100000502000300010000050300000000030001020300000700",
        ),
        (
            "inline for r, i in [[name: \"first\"], [value: \"second\"]] { if r.name != nil { Text(r.name) } else { Text(r.value) } }\n",
            "4c4f4f4d04000300056669727374067365636f6e64000000000003030001000005010003000100000502000000000200010200000700",
        ),
        (
            "Text(\"a\").glass(4).glassGroup().aboveNatives(true, inScroll: false)\n",
            "4c4f4f4d060007000161086d6174657269616c0672616469757305676c61737308696e5363726f6c6c0576616c756502020203020506000000000001030004000005015700080005040308c7000300c9000801010200000000070000",
        ),
        (
            "Text(\"test\").markdown().hardEdges().selectable().zIndex(2)\n",
            "4c4f4f4d04000200047465737400000000000103000500000501430002960002380002ae000304000000000700",
        ),
        (
            "InfiniteProgress(nil).backdrop(material: \"menu\", blur: 2)\n",
            "4c4f4f4d0600040004626c7572086d6174657269616c046d656e7501020102000000000001200002760000570008000304050300000000070000",
        ),
        (
            "Text(\"x\").mask(shape: \"circle\")\n",
            "4c4f4f4d04000300017806636972636c65000000000001030002000005014f000502000000000700",
        ),
        (
            "Text(\"a\").mask { Circle() }\n",
            "4c4f4f4d04000300016107636f6e74656e7400000000000403000100000501001200000002000161000201010200014f0005020200020300000700",
        ),
        (
            "inline for x in [[values: [1, 2, 3]]] { if any(slice(x.values, 0, 2), v => v == 2) { Text(str(x.values.count)) } }\n",
            "4c4f4f4d04000200013300000000000103000100000501000000000700",
        ),
    ];
    for (source, expected) in cases {
        let result = compile(source, &options).unwrap();
        let bytes = result.document.encoded().unwrap();
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, expected, "{source}");
    }
}
