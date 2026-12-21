"""Exercise the evidence and uncertainty boundaries of the planet catalog."""
import unittest

from prepare_stellar import (
    BLUE_GIANT,
    COLD_ROCKY,
    GAS_GIANT,
    ROCKY,
    SUB_NEPTUNE,
    UNKNOWN,
    planet,
)


class PlanetAppearanceTests(unittest.TestCase):
    def row(self, **updates):
        return {
            "pl_name": "Example b",
            "discoverymethod": "Transit",
            "cb_flag": "0",
            "pl_orbper": "2",
            "pl_orbsmax": ".03",
            "pl_orbeccen": "0",
            "pl_orbincl": "89",
            "pl_rade": "1.2",
            "pl_rade_reflink": "Published radius",
            "pl_bmasse": "1.8",
            "pl_bmassprov": "Mass",
            **updates,
        }

    def test_calculated_and_limited_radii_cannot_imply_rocky_surface(self):
        for fields in (
            {"pl_rade_reflink": "<a refstr=CALCULATED_VALUE>Calculated Value</a>"},
            {"pl_rade_reflink": ""},
            {"pl_radelim": "1"},
            {"pl_rade": ""},
        ):
            with self.subTest(fields=fields):
                body = planet(self.row(**fields))
                self.assertEqual(body["appearance"][0], UNKNOWN)
                self.assertNotIn("Bulk density", body["detail"])

    def test_minimum_mass_or_radius_derived_mass_cannot_supply_bulk_density(self):
        for provenance in ("M-R relationship", "Msini", ""):
            with self.subTest(provenance=provenance):
                body = planet(self.row(pl_bmassprov=provenance, pl_dens="6.0"))
                self.assertEqual(body["appearance"][0], ROCKY)
                self.assertNotIn("Bulk density", body["detail"])

    def test_independent_density_can_shift_a_small_planet_to_volatile_rich(self):
        body = planet(self.row(pl_bmasse=".7", pl_insol="1"))
        self.assertEqual(body["appearance"][0], SUB_NEPTUNE)
        self.assertIn("Bulk density", body["detail"])

    def test_irradiation_and_eccentricity_change_the_appearance_independently(self):
        cool = planet(self.row(pl_insol=".2"))["appearance"]
        eccentric = planet(self.row(pl_insol=".2", pl_orbeccen=".25"))["appearance"]
        warm = planet(self.row(pl_insol="2"))["appearance"]
        self.assertEqual(cool[0], COLD_ROCKY)
        self.assertEqual(warm[0], ROCKY)
        self.assertEqual(cool[:3], eccentric[:3])
        self.assertGreaterEqual(cool[3], .5)
        self.assertLess(eccentric[3], .5)

    def test_imaging_temperature_does_not_imply_heating_by_the_host(self):
        body = planet(self.row(discoverymethod="Imaging", pl_rade="13", pl_bmasse="800", pl_eqt="1400"))
        self.assertEqual(body["appearance"][0], GAS_GIANT)
        self.assertEqual(body["temp"], 1400)
        self.assertIn("Catalog effective temperature", body["detail"])

    def test_each_trappist_planet_has_a_distinct_sourced_scenario(self):
        trappist = [planet(self.row(pl_name=f"TRAPPIST-1 {letter}")) for letter in "bcdefgh"]
        self.assertEqual(len({tuple(body["appearance"]) for body in trappist}), 7)
        self.assertTrue(all("Synchronous rotation assumed" in body["detail"] for body in trappist))
        self.assertEqual([body["appearance"][0] for body in trappist], [ROCKY] * 4 + [COLD_ROCKY] * 3)
        self.assertEqual(planet(self.row(pl_name="HD 189733 b"))["appearance"][0], BLUE_GIANT)


if __name__ == "__main__":
    unittest.main()
