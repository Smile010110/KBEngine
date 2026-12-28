using Godot;
using KBEngine;

public partial class NexClient : GodotKBEMain
{
    public override void _Ready()
    {
        base._Ready();
        foreach (var module in EntityDef.moduledefs.Values)
        {
            if (module.entityScript == null || module.entityScript.IsAbstract)
            {
                GD.PushError($"Missing client implementation for {module.name}");
                return;
            }
        }

        var status = $"NEX    /    SDK ready    /    {EntityDef.moduledefs.Count} modules    /    Offline";
        GetNode<Label>("Status").Text = status;
        GD.Print(status);
    }

    public override void _ExitTree()
    {
        OnDestroy();
    }
}
