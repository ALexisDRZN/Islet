//! Resortes: todo lo que se mueve en la isla usa uno, así cambiar de destino a medio camino nunca da saltos.
#[derive(Clone, Copy, Debug)]
pub struct Spring { pub value: f32, pub velocity: f32, pub target: f32, pub stiffness: f32, pub damping: f32 }

impl Spring {
    /// `response`: segundos aproximados del movimiento. `ratio`: 1.0 sin rebote; 0.75 rebota un poco.
    pub fn new(value: f32, response: f32, ratio: f32) -> Self {
        let w = std::f32::consts::TAU / response.max(0.01);
        Self { value, velocity: 0.0, target: value, stiffness: w * w, damping: 2.0 * ratio * w }
    }
    pub fn to(&mut self, target: f32) { self.target = target; }
    pub fn snap(&mut self, value: f32) { self.value = value; self.target = value; self.velocity = 0.0; }
    pub fn step(&mut self, dt: f32) {
        // Subpasos fijos: estable aunque un cuadro tarde.
        let dt = dt.clamp(0.0, 0.1);
        let n = (dt / 0.004).ceil().max(1.0);
        let h = dt / n;
        for _ in 0..n as u32 {
            self.velocity += (self.stiffness * (self.target - self.value) - self.damping * self.velocity) * h;
            self.value += self.velocity * h;
        }
        if self.at_rest() { self.snap(self.target); }
    }
    pub fn at_rest(&self) -> bool { (self.target - self.value).abs() < 0.002 && self.velocity.abs() < 0.02 }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn llega_y_se_detiene() {
        let mut s = Spring::new(0.0, 0.35, 0.8);
        s.to(400.0);
        for _ in 0..300 { s.step(1.0 / 144.0); }
        assert_eq!(s.value, 400.0);
        assert!(s.at_rest());
    }
    #[test]
    fn aguanta_cuadros_lentos() {
        let mut s = Spring::new(0.0, 0.25, 0.7);
        s.to(1.0);
        for _ in 0..60 { s.step(0.5); assert!(s.value.is_finite() && s.value.abs() < 3.0); }
    }
}
