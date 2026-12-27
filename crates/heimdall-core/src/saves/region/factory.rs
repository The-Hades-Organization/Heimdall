//! The cities that come with TheoTown 1.12.98a, as in a new install. Nothing else tells
//! them from those of the person: some come marked as created, and some with an older copy.
//!
//! A version of the game with others only makes their regions show up in the list.

use heimdall_types::City;

/// File, id and save counter of each city of a region.
type Cities = [(&'static str, &'static str, u64)];

/// By the name of the folder.
#[rustfmt::skip]
const REGIONS: &[(&str, &Cities)] = &[
    ("default", &[
        ("0_0.city", "SmTQqCNApkdL1jly", 8),
        ("0_4.city", "Lw6OYk6h03Zi0UBq", 6),
        ("0_8.city", "qr5mSKFeauSTZYFZ", 5),
        ("10_0.city", "3qL4UJ8NXLov1TlH", 13),
        ("10_2.city", "FP96bVQBX3DGbeOk", 6),
        ("10_4.city", "I385VpYXXndHWP9m", 6),
        ("10_6.city", "6CXXE5gVSCkqlJMJ", 6),
        ("4_0.city", "W3wR8Z35T5b7adUy", 8),
        ("4_2.city", "uGqzeWFquCcMXq2f", 9),
        ("4_4.city", "utZ16IWQ3njOHm76", 6),
        ("4_6.city", "hPZgzhTUCPsRWpr5", 6),
        ("4_8.city", "i97YO2FliqLgqk45", 8),
        ("6_0.city", "qS8N47ogkTiQFr39", 6),
        ("6_2.city", "hQEfqPEH4pExck03", 3),
        ("6_3.city", "BRBIfjUU7sapVMhR", 2),
        ("6_4.city", "g1ScngXfc5CHDmLN", 8),
        ("6_5.city", "HArUSaLfXc5reVqm", 2),
        ("6_6.city", "rjicIzkqVYB5OTj6", 4),
        ("7_2.city", "LgPan0GAHTh5i73R", 4),
        ("7_3.city", "NbqxskaHecu8etZN", 3),
        ("7_4.city", "gJ7CG5w1sC7RdIEx", 18),
        ("7_5.city", "JeBeAouaJJWiSas6", 4),
        ("8_0.city", "qayBIjG0EEkY1Jac", 6),
        ("8_2.city", "uyd076t7thSLhyKA", 3),
        ("8_3.city", "DmN2yG6w0hYJ1vTR", 3),
        ("8_4.city", "tRuSYNeC9rhY9OO2", 6),
        ("8_5.city", "pnPwhH49MptCponU", 3),
        ("8_6.city", "adKGzrEcNXZ29kxT", 4),
        ("8_8.city", "fATmhvmc9Vjd0nZe", 6),
        ("9_2.city", "Gw1LFdbhJ2deTyJs", 4),
        ("9_3.city", "3DO4rDeMB3fha2ai", 2),
        ("9_4.city", "vG68tsGQNW4iumZ7", 7),
        ("9_5.city", "u1Vb7df7FyRZ6BHv", 2),
    ]),
    ("flatearth", &[
        ("0_4.city", "RVkZVt0AxwPz9XwZ", 42),
        ("10_2.city", "yzxo2kjXP9bG39NA", 8),
        ("10_3.city", "S8pQfACLS0v7aAzo", 3),
        ("10_8.city", "o8ZXi0eOvsy7MlhL", 8),
        ("10_9.city", "JqtTTamNrtoigAgJ", 4),
        ("1_2.city", "f7dNPHX903BqJfFG", 66),
        ("1_3.city", "QPkVxYfiVt2rRZwj", 49),
        ("1_8.city", "GnebkLAvPFeYbRWI", 4),
        ("1_9.city", "69Ja99ndDcuhTZ6X", 4),
        ("2_1.city", "h1giMD6LrEZCPbgu", 1),
        ("2_10.city", "Q1FLuDfiCTNRyxOE", 2),
        ("2_2.city", "WAH3gnwdD3T6QKeO", 63),
        ("2_8.city", "zBjLgv0HLRhb7hsQ", 23),
        ("3_1.city", "gdLRxiBDz08jqiuT", 1),
        ("3_10.city", "xgCZXtV09As2C3gb", 2),
        ("4_0.city", "IkPatAThc1o5pB1f", 3),
        ("4_4.city", "FNkHaCasIdzJV5DT", 14),
        ("4_8.city", "otPNZ9fP1tP4NrjK", 26),
        ("8_1.city", "zXNhVkjFOnkLsUN5", 3),
        ("8_10.city", "ub57WdU5QcVPomUt", 3),
        ("8_2.city", "sWbLAW62oTRSJ7K7", 4),
        ("8_4.city", "n1yMzkoxVFwe3Esj", 10),
        ("8_8.city", "Ccl1Y1j7jC4wgjtQ", 9),
        ("9_1.city", "hp478QPjbRBbsN7L", 5),
        ("9_10.city", "QBFdvcn2Jmla75f9", 2),
    ]),
    ("tributaries", &[
        ("0_0.city", "Z4uphS9uJVGhJs1o", 27),
        ("0_12.city", "IMoHpSCibuVYIWAe", 10),
        ("0_8.city", "P1aWcKuF3kXVbhMG", 19),
        ("12_0.city", "Zt8po6lLmR1GsXWS", 15),
        ("12_4.city", "lM834kXzXHHIIEmk", 7),
        ("4_12.city", "dbG4znFFQ7qwm1NC", 6),
        ("4_8.city", "78WyNacXd7a356Y9", 9),
        ("8_0.city", "5P9l86zV0ZjXMAdz", 13),
        ("8_4.city", "k5CdOarqsYmvV9pl", 12),
        ("8_8.city", "Z214Dn9DYsqeqE0k", 28),
    ]),
];

/// The one city that was read only after somebody played it. Its counter is what the log of
/// the game leads to, so a lower one is also from the factory, as long as nobody spent more
/// time in it than this.
const DEDUCED: (&str, &str) = ("default", "7_4.city");
const DEDUCED_PLAYED: u64 = 0;

/// `None` for a region that does not come with the game.
pub fn cities(region: &str) -> Option<&'static Cities> {
    let found = REGIONS.iter().find(|(name, _)| *name == region);
    found.map(|(_, cities)| *cities)
}

pub fn has(region: &str, file: &str, city: &City) -> bool {
    let mut cities = cities(region).into_iter().flatten();
    cities.any(|(own_file, own_id, counter)| {
        (*own_file, *own_id) == (file, city.id.as_str())
            && if (region, file) == DEDUCED {
                city.times_saved <= *counter && (0..=DEDUCED_PLAYED).contains(&city.played)
            } else {
                city.times_saved == *counter
            }
    })
}
