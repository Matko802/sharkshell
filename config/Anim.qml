import QtQuick

NumberAnimation {
  enum Type {
    StandardSmall = 0,
    Standard,
    StandardLarge,
    StandardExtraLarge,
    EmphasizedSmall,
    Emphasized,
    EmphasizedLarge,
    EmphasizedExtraLarge,
    FastSpatial,
    DefaultSpatial,
    SlowSpatial,
    FastEffects,
    DefaultEffects,
    SlowEffects
  }

  property int type: Anim.DefaultSpatial

  duration: {
    if (type === Anim.FastSpatial)
      return M3.motionExpressiveFastSpatial
    if (type === Anim.DefaultSpatial)
      return M3.motionExpressiveDefaultSpatial
    if (type === Anim.SlowSpatial)
      return M3.motionExpressiveSlowSpatial
    if (type === Anim.FastEffects)
      return M3.motionExpressiveFastEffects
    if (type === Anim.DefaultEffects)
      return M3.motionExpressiveDefaultEffects
    if (type === Anim.SlowEffects)
      return M3.motionExpressiveSlowEffects
    if (type === Anim.StandardSmall)
      return M3.motionStandardSmall
    if (type === Anim.StandardLarge)
      return M3.motionStandardLarge
    if (type === Anim.StandardExtraLarge)
      return M3.motionStandardExtraLarge
    return M3.motionStandard
  }

  easing.type: Easing.BezierSpline
  easing.bezierCurve: {
    if (type === Anim.FastSpatial)
      return M3.expressiveFastSpatial
    if (type === Anim.DefaultSpatial)
      return M3.expressiveDefaultSpatial
    if (type === Anim.SlowSpatial)
      return M3.expressiveSlowSpatial
    if (type === Anim.FastEffects)
      return M3.expressiveFastEffects
    if (type === Anim.DefaultEffects)
      return M3.expressiveDefaultEffects
    if (type === Anim.SlowEffects)
      return M3.expressiveSlowEffects
    if (type >= Anim.EmphasizedSmall && type <= Anim.EmphasizedExtraLarge)
      return M3.emphasized
    return M3.standardCurve
  }
}
