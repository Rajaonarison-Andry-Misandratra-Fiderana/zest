//! Every query pack must COMPILE against its grammar, for every language.
//!
//! A pattern that names a node kind the grammar does not have is not a soft failure:
//! `Query::new` rejects the whole pack, so that command silently returns nothing for
//! that language — `defs` finding no definition while `symbols` finds the same name is
//! exactly what a mistyped pattern looks like from the outside. Grammar upgrades rename
//! node kinds, so this is a standing guard, not a one-off check.

use pith::lang::Lang;
use tree_sitter::Query;

#[test]
fn every_query_pack_compiles_for_every_language() {
    let mut broken: Vec<String> = Vec::new();
    for l in Lang::ALL {
        for (name, src) in [
            ("defs", l.defs_q()),
            ("refs", l.refs_q()),
            ("calls", l.calls_q()),
            ("writes", l.writes_q()),
            ("members", l.members_q()),
            ("symbols", l.symbols_q()),
        ] {
            if let Err(e) = Query::new(&l.ts_language(), src) {
                broken.push(format!("{:?}/{}: {:?}", l, name, e));
            }
        }
    }
    assert!(broken.is_empty(), "query packs rejected by their grammar:\n{}", broken.join("\n"));
}

#[test]
fn every_language_maps_from_at_least_one_extension() {
    for l in Lang::ALL {
        let hit = Lang::EXTS
            .iter()
            .any(|e| Lang::from_path(std::path::Path::new(&format!("x.{}", e))) == Some(l));
        assert!(hit, "{:?} is in ALL but no extension resolves to it", l);
    }
}
