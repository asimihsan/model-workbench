# Package installation

Can installing a new version break a package that already works?
Choose **Open in the workbench** below. The model starts with an empty
installation and a catalog of three packages.

1. Select `inferred` and `VersionClash`. In **Advanced search options**,
   enter `name` under **Canonical keys** and run the check. Two versions can
   share a name. The model gives each package a unique pair with
   `allDistinct(name, version)`. Choose **Use name and version** and run
   again. The first matching catalog shows a possible conflict. The search
   can stop there, so the count only covers the representatives it visited.
2. Choose **Clear canonical keys**. Run `InstalledDependencies` in
   `inferred`. Follow the `requires` relation in the witness. Even a package
   named `Lib` can depend on one named `App`. Which install removes a version
   that another package still needs? Choose **Verify by replay**.
3. Switch to `guarded` and run the same invariant. The guard checks that
   every dependency survives the proposed installation. The invariant holds
   within this scope. Could a policy that blocks every installation pass too?
4. Run `CanInstall` in `guarded`. The witness shows a package with dependencies
   can still install in a catalog with a clash. Only one version of each
   name can be installed at a time. This example leaves open whether every
   requested upgrade can succeed.

```{workbench-examples} packages
```
