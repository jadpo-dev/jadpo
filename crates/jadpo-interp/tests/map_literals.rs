//! Area 2, "A map literal" (chunk Q13), run: a map literal is a map like
//! any other, its entries in the canonical order of their keys whatever
//! order they are written in, its values worked out in the order written,
//! and a constant can hold one.

use std::collections::BTreeMap;
use std::rc::Rc;

use crate::support::{int, list, main, text, value};

use jadpo_interp::Value;

const SOURCE: &str = r#"type Label = Text {
    min_length: 1
}

type Weight = Int {
    min: 0
}

type Flag = Bool {}

type Region = Enum {
    mainland
    islands
    overseas
}

type Charges = Map<Region, Weight> {
    min_length: 1
}

library delivery {
    constant base: Weight = 395

    constant charges: Charges = [
        Region.overseas: 1495,
        Region.mainland: base,
        Region.islands: Weight(base * 2 + 5)
    ]

    function charge(region: Region) -> Weight {
        var found: Weight = match map.get(charges, region) {
            some(charge) -> charge
            none -> 0
        }
        return found
    }

    function regions() -> Weight {
        return Weight(map.count(charges))
    }

    function all() -> List<Weight> {
        return map.values(charges)
    }
}

function islands() -> Weight {
    return delivery.charge(Region.islands)
}

function overseas() -> Weight {
    return delivery.charge(Region.overseas)
}

function counted() -> Weight {
    return delivery.regions()
}

function every_charge() -> List<Weight> {
    return delivery.all()
}

function stock(extra: Weight) -> Map<Label, Weight> {
    var on_hand: Map<Label, Weight> = ["rye": Weight(extra + 1), "bap": 0]
    return on_hand
}

function same(extra: Weight) -> Flag {
    var none_yet: Map<Label, Weight> = []
    return Flag(stock(extra) == map.with(map.with(none_yet, "bap", 0), "rye", Weight(extra + 1)))
}
"#;

#[test]
fn a_map_literal_is_a_map_in_the_canonical_order_of_its_keys() {
    let program = main(SOURCE).with_proof_checks();
    let stock = value(&program, "stock", vec![int(3)]);
    let expected: BTreeMap<Value, Value> = [(text("bap"), int(0)), (text("rye"), int(4))]
        .into_iter()
        .collect();
    assert_eq!(stock, Value::Map(Rc::new(expected)));
    assert_eq!(value(&program, "same", vec![int(3)]), Value::Bool(true));
}

#[test]
fn a_constant_holds_a_map_literal() {
    let program = main(SOURCE).with_proof_checks();
    assert_eq!(value(&program, "islands", vec![]), int(795));
    assert_eq!(value(&program, "overseas", vec![]), int(1495));
    assert_eq!(value(&program, "counted", vec![]), int(3));
    // In the variants' declared order, not as written.
    assert_eq!(
        value(&program, "every_charge", vec![]),
        list(vec![int(395), int(795), int(1495)])
    );
}
