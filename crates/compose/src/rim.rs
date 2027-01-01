//! The line around a piece of glass. A path cannot follow an expression, but its place and its size can: so each corner is
//! the same path of size 1, and straight lines join them.
use crate::gfx::Gfx;
use smooth_shapes::corner;
use windows::core::*;
use windows::Graphics::{IGeometrySource2D, IGeometrySource2D_Impl};
use windows::Win32::Foundation::E_NOTIMPL;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::System::WinRT::Graphics::Direct2D::*;
use windows::UI::Composition::*;
use windows_numerics::Vector2;

#[implement(IGeometrySource2D, IGeometrySource2DInterop)]
struct Source(ID2D1Geometry);

impl IGeometrySource2D_Impl for Source_Impl {}
impl IGeometrySource2DInterop_Impl for Source_Impl {
    fn GetGeometry(&self) -> Result<ID2D1Geometry> {
        Ok(self.0.clone())
    }
    fn TryGetGeometryUsingFactory(&self, _: Ref<ID2D1Factory>) -> Result<ID2D1Geometry> {
        Err(E_NOTIMPL.into())
    }
}

/// An upper left corner that reaches as far as 1.
fn corner_path(gfx: &Gfx) -> Result<CompositionPath> {
    let p = corner::outline(1.0).map(|(x, y)| Vector2 { X: x, Y: y });
    unsafe {
        let g = gfx.factory.CreatePathGeometry()?;
        let s = g.Open()?;
        s.BeginFigure(p[0], D2D1_FIGURE_BEGIN_HOLLOW);
        s.AddBezier(&D2D1_BEZIER_SEGMENT { point1: p[1], point2: p[2], point3: p[3] });
        s.AddBezier(&D2D1_BEZIER_SEGMENT { point1: p[4], point2: p[5], point3: p[6] });
        s.EndFigure(D2D1_FIGURE_END_OPEN);
        s.Close()?;
        CompositionPath::Create(&IGeometrySource2D::from(Source(g.cast()?)))
    }
}

/// `expr` makes a formula in which `g` is the shape, `reach` is how far its corners go.
pub(crate) fn rim(gfx: &Gfx, expr: impl Fn(&HSTRING) -> Result<ExpressionAnimation>, reach: &str) -> Result<ShapeVisual> {
    let c = &gfx.compositor;
    let rim = c.CreateShapeVisual()?;
    let add = |s: &CompositionSpriteShape| -> Result<()> {
        s.SetStrokeThickness(1.0)?;
        rim.Shapes()?.Append(s)
    };
    // The middle of the line is half a pixel inside.
    let (left, top) = ("(g.px - g.w * g.ax + 0.5)", "(g.py - g.h * g.ay + 0.5)");
    let (right, bottom) = (format!("({left} + Max(g.w - 1, 0))"), format!("({top} + Max(g.h - 1, 0))"));
    let q = format!("Max({reach} - 0.5, 0.01)");

    let path = c.CreatePathGeometryWithPath(&corner_path(gfx)?)?;
    for (x, y, sx, sy) in [(left, top, "", ""), (&right, top, "-", ""), (&right, &bottom, "-", "-"), (left, &bottom, "", "-")] {
        let s = c.CreateSpriteShapeWithGeometry(&path)?;
        s.SetIsStrokeNonScaling(true)?;
        s.StartAnimation(h!("Offset"), &expr(&HSTRING::from(format!("Vector2({x}, {y})")))?)?;
        s.StartAnimation(h!("Scale"), &expr(&HSTRING::from(format!("Vector2({sx}{q}, {sy}{q})")))?)?;
        add(&s)?;
    }
    let across = |y: &str| [format!("Vector2({left} + {q}, {y})"), format!("Vector2({right} - {q}, {y})")];
    let down = |x: &str| [format!("Vector2({x}, {top} + {q})"), format!("Vector2({x}, {bottom} - {q})")];
    for [from, to] in [across(top), across(&bottom), down(left), down(&right)] {
        let line = c.CreateLineGeometry()?;
        line.StartAnimation(h!("Start"), &expr(&HSTRING::from(from))?)?;
        line.StartAnimation(h!("End"), &expr(&HSTRING::from(to))?)?;
        add(&c.CreateSpriteShapeWithGeometry(&line)?)?;
    }
    Ok(rim)
}
