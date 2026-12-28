using System;

namespace KBEngine;

public class Player : PlayerBase
{
    public event Action<SKILL_CAST_RESULT> SkillCastResult;
    public event Action<SKILL_EFFECT_RESULT> SkillEffectResult;

    public override void on_skill_cast_result(SKILL_CAST_RESULT result) => SkillCastResult?.Invoke(result);
    public override void on_skill_effect_result(SKILL_EFFECT_RESULT result) => SkillEffectResult?.Invoke(result);
}

public class Monster : MonsterBase
{
    public event Action<SKILL_EFFECT_RESULT> SkillEffectResult;

    public override void on_skill_effect_result(SKILL_EFFECT_RESULT result) => SkillEffectResult?.Invoke(result);
}

public class Npc : NpcBase { }
public class Motion : MotionBase { }
