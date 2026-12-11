# Put disk images here

- A game with one disk: put the `.d64` or `.g64` file directly in this folder.
- A game with several disks: create one subfolder per game and put all of its
  disks in there.

```
Disks/
├── SomeGame.d64
└── Big Adventure/
    ├── Big_Adventure_Boot.d64
    ├── Big_Adventure_Disk_1.d64
    └── Big_Adventure_Disk_2.d64
```

A disk with "boot" in its name is inserted first, the others follow in
alphabetical order. Files in this folder are ignored by Git.

See the [main README](../README.md#3-get-games-and-music) for where to get games.
