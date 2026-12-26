//! Berechnet die Farbe eines Lichtpunkts zu einem Zeitpunkt, samt aller darübergelegten Ebenen.
use crate::modell::{Effekt, Licht, MAX_EBENEN, Rgb, rgb};
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy)]
struct Schicht {
    effekt: Effekt,
    farbe: (f64, f64, f64),
    hell: f64,
    phase: f64,
    t: f64,
}

/// Ein Bild: ein Licht zu einem Zeitpunkt, bei Bedarf gedimmt.
pub struct Bild<'a> {
    pub licht: &'a Licht,
    pub t: f64,
    pub dimmer: f64,
    grund: Schicht,
    ebenen: [Schicht; MAX_EBENEN],
}

impl<'a> Bild<'a> {
    pub fn neu(licht: &'a Licht, t: f64, dimmer: f64) -> Bild<'a> {
        let mut ebenen = [Schicht::neu(licht, t); MAX_EBENEN];
        for (s, l) in ebenen.iter_mut().zip(&licht.ebenen) {
            *s = Schicht::neu(l, t);
        }
        Bild { licht, t, dimmer, grund: Schicht::neu(licht, t), ebenen }
    }

    /// `x`: Lage von links (0) nach rechts (1), `i`: Nummer des Lichtpunkts
    pub fn farbe(&self, x: f64, i: u32) -> Rgb {
        let g = &self.grund;
        let mut s = g.staerke(x, i);
        // Der Grundeffekt soll nie ganz schwarz werden, wo er nur gerade schwach ist
        match g.effekt {
            Effekt::Welle => s = 0.08 + 0.92 * s,
            Effekt::Funkeln => s = s.max(0.04),
            _ => {}
        }
        s *= g.hell;
        let (r, gr, b) = g.volle(x);
        let mut c = (r * s, gr * s, b * s);
        for e in self.ebenen.iter().take(self.licht.ebenen.len()) {
            // Je stärker der Effekt hier gerade leuchtet, desto mehr überdeckt er alles darunter
            let d = e.staerke(x, i) * e.hell;
            let v = e.volle(x);
            c = (c.0 + (v.0 - c.0) * d, c.1 + (v.1 - c.1) * d, c.2 + (v.2 - c.2) * d);
        }
        rgb((c.0 * self.dimmer) as u8, (c.1 * self.dimmer) as u8, (c.2 * self.dimmer) as u8)
    }
}

impl Schicht {
    fn neu(l: &Licht, t: f64) -> Schicht {
        let tempo = l.tempo as f64;
        Schicht {
            effekt: l.effekt,
            farbe: (l.farbe.r as f64, l.farbe.g as f64, l.farbe.b as f64),
            hell: l.helligkeit as f64 / 100.0,
            // Eine Runde dauert 12 s (langsam) bis 1 s (schnell)
            phase: t / (12.0 * (1.0f64 / 12.0).powf(tempo / 100.0)) % 1.0,
            t: t * (0.4 + tempo / 40.0),
        }
    }

    /// Wie stark der Effekt an dieser Stelle leuchtet (0 bis 1).
    fn staerke(&self, x: f64, i: u32) -> f64 {
        match self.effekt {
            Effekt::Aus => 0.0,
            Effekt::Atmen => 0.5 - 0.5 * (self.phase * TAU).cos(),
            Effekt::Welle => (0.5 + 0.5 * ((x - self.phase) * TAU).cos()).powi(2),
            Effekt::Lauflicht => {
                let d = (x - self.phase).abs();
                (1.0 - d.min(1.0 - d) * 7.0).max(0.0)
            }
            Effekt::Funkeln => {
                let z = self.t + zufall(i) * 5.0;
                if zufall(i.wrapping_mul(7919).wrapping_add(z as u32)) > 0.6 { (z.fract() * PI).sin() } else { 0.0 }
            }
            Effekt::Blinken => ((self.phase * 2.0) % 1.0 < 0.5) as u8 as f64,
            _ => 1.0,
        }
    }

    /// Die Farbe bei voller Stärke.
    fn volle(&self, x: f64) -> (f64, f64, f64) {
        match self.effekt {
            Effekt::Farbwechsel => bunt(self.phase),
            Effekt::Regenbogen => bunt(self.phase - x),
            _ => self.farbe,
        }
    }
}

/// Reine Farbe zu einem Farbton von 0 bis 1.
pub fn bunt(h: f64) -> (f64, f64, f64) {
    let h = h.rem_euclid(1.0) * 6.0;
    let k = |n: f64| {
        let k = (n + h) % 6.0;
        255.0 * (1.0 - k.min(4.0 - k).clamp(0.0, 1.0))
    };
    (k(5.0), k(3.0), k(1.0))
}

fn zufall(n: u32) -> f64 {
    let mut h = n.wrapping_mul(2654435761);
    h ^= h >> 15;
    h = h.wrapping_mul(2246822519);
    h ^= h >> 13;
    h as f64 / u32::MAX as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn farben_ebenen_und_dimmer() {
        let mut l = Licht { farbe: rgb(200, 100, 0), ..Licht::default() };
        assert_eq!(Bild::neu(&l, 3.0, 1.0).farbe(0.3, 7), rgb(200, 100, 0));
        assert_eq!(Bild::neu(&l, 3.0, 0.1).farbe(0.3, 7), rgb(20, 10, 0));
        // Eine volle Ebene überdeckt alles, eine halbe mischt
        l.ebenen = vec![Licht { farbe: rgb(0, 0, 200), ..Licht::default() }];
        assert_eq!(Bild::neu(&l, 0.0, 1.0).farbe(0.5, 0), rgb(0, 0, 200));
        l.ebenen[0].helligkeit = 50;
        assert_eq!(Bild::neu(&l, 0.0, 1.0).farbe(0.5, 0), rgb(100, 50, 100));
        assert_eq!(Bild::neu(&Licht::aus(), 5.0, 1.0).farbe(0.5, 0), rgb(0, 0, 0));
        assert_eq!((bunt(0.0), bunt(1.0 / 3.0)), ((255.0, 0.0, 0.0), (0.0, 255.0, 0.0)));
    }

    #[test]
    fn jeder_effekt_bleibt_ueber_wochen_stabil() {
        for effekt in Effekt::ALLE {
            let l = Licht { effekt, tempo: 100, ..Licht::default() };
            for t in [0.0, 0.7, 86400.0 * 60.0] {
                for i in 0..200 {
                    Bild::neu(&l, t, 1.0).farbe(i as f64 / 200.0, i);
                }
            }
        }
    }
}
