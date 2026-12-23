# Why 245 + 327 overcounts the reachable objects

In a disposable Git history, checkpoint refs reach an estimated 245 bytes of objects and ordinary refs reach 327. Adding the columns gives 572 bytes. But some objects appear in both sets: the measured union is **529 bytes**, with 43 shared.

The independent Git comparison records the two sets and their union separately. It also records that the files and modification times stayed unchanged. These are Git’s object-size estimates for this fixture, not the physical disk space that deleting a ref would recover.

[Recorded Git comparison](../proof/oracle.json) · [How to reproduce the measurements](../docs/comparison.md)
