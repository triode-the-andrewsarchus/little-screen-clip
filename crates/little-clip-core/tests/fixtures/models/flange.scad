/* [Mounting plate] */
// Outside diameter in millimeters
diameter = 64; // [50:2:90]
thickness = 5; // [2:0.5:10]
holes = 6; // [3:Triangle, 4:Square, 6:Hexagon, 8:Octagon]
collar = true;
/* [Hidden] */
$fn = 48;

module blank(d, h) {
    cylinder(d = d, h = h);
    if (collar) cylinder(d = 31, h = h + 7);
}

module flange() {
    difference() {
        blank(diameter, thickness);
        translate([0, 0, -1]) cylinder(d = 22, h = thickness + 10);
        for (i = [0 : holes - 1])
            rotate([0, 0, i * 360 / holes])
                translate([diameter / 2 - 6, 0, -1])
                    cylinder(d = 5, h = thickness + 2);
    }
}

flange();
