namespace MultiWindowShare.Core;

public readonly record struct ProcessEntry(int Id, int ParentId, long CreatedAt);

public sealed record AudioPlan(IReadOnlyList<int> Capture, IReadOnlyList<int> ContainsSelf);

public static class ProcessTree
{
    public static bool IsAncestor(IReadOnlyDictionary<int, ProcessEntry> processes, int ancestor, int id)
    {
        int current = id;
        for (int hops = 0; hops < processes.Count; hops++)
        {
            if (!processes.TryGetValue(current, out ProcessEntry entry)
                || entry.ParentId == current
                || !processes.TryGetValue(entry.ParentId, out ProcessEntry parent)
                || (entry.CreatedAt != 0 && parent.CreatedAt > entry.CreatedAt))
            {
                return false;
            }

            if (parent.Id == ancestor)
            {
                return true;
            }

            current = parent.Id;
        }

        return false;
    }

    public static AudioPlan Plan(IReadOnlyDictionary<int, ProcessEntry> processes, int self, IEnumerable<int> sources)
    {
        List<int> distinct = [.. sources.Distinct()];
        List<int> containsSelf = [.. distinct.Where(id => id == self || IsAncestor(processes, id, self))];
        List<int> candidates = [.. distinct.Except(containsSelf)];
        List<int> capture = [.. candidates.Where(id => !candidates.Any(other => other != id && IsAncestor(processes, other, id)))];
        return new AudioPlan(capture, containsSelf);
    }
}
