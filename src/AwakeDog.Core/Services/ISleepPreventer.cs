namespace AwakeDog.Core.Services;

public interface ISleepPreventer : IDisposable
{
    bool IsPreventingSleep { get; }

    bool IsPreventingDisplaySleep { get; }

    void SetSleepPrevention(bool preventSystemSleep, bool preventDisplaySleep);
}
