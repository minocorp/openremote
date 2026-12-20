using System.Collections.ObjectModel;

namespace OpenRemote.Core;

public static class CollectionSync
{
    public static void Sync<T, TKey>(this ObservableCollection<T> target, IReadOnlyList<T> source, Func<T, TKey> key)
    {
        var comparer = EqualityComparer<TKey>.Default;
        for (var index = 0; index < source.Count; index++)
        {
            var wanted = source[index];
            var found = -1;
            for (var probe = index; probe < target.Count && found < 0; probe++)
            {
                found = comparer.Equals(key(target[probe]), key(wanted)) ? probe : -1;
            }
            if (found < 0)
            {
                target.Insert(index, wanted);
                continue;
            }
            if (found != index)
            {
                target.Move(found, index);
            }
            if (!EqualityComparer<T>.Default.Equals(target[index], wanted))
            {
                target[index] = wanted;
            }
        }
        while (target.Count > source.Count)
        {
            target.RemoveAt(target.Count - 1);
        }
    }
}
