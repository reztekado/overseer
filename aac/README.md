# AAC library for overseer

[Português](#biblioteca-aac-para-o-overseer)

With this separate library, overseer can measure AAC streams (AAC-LC, HE-AAC and xHE-AAC). It is never a part of the overseer zip file. You can get it compiled, in a zip file of its own, from the [test build](https://github.com/reztekado/overseer/releases/tag/test), or compile it from the source in the folder `aac`.

**Before you use or compile it:**

- The decoder is the Fraunhofer FDK AAC Codec Library for Android. Read its license in the file [NOTICE](NOTICE). It is not the license of overseer.
- That license gives no patent license. Compile and use the library only if you have the necessary permission for your country and your purpose.
- Do not give the compiled library to other persons, alone or together with overseer, before you check the license and the patents.

**To use the compiled library:** copy the file with the ending `.dll` or `.so` into the folder of the overseer program.

**To compile:** put the folder `aac` in the folder of the overseer program, and use one command. An internet connection is necessary.

| System | Prepare one time | Command |
|---|---|---|
| Fedora | `sudo dnf install cargo gcc` | `sh aac/build.sh` |
| Windows 10 and 11 | Install [rustup](https://rustup.rs). Visual Studio is not necessary | `aac\build.cmd` |

The command downloads the source code of the decoder, compiles the library, and puts it next to the overseer program. To remove AAC, delete this file:

- Windows: `overseer-aac-windows-x64.dll`
- Fedora on x64: `liboverseer-aac-linux-x64.so`
- Fedora on 64-bit ARM: `liboverseer-aac-linux-arm64.so`

Our own files in this folder have the MIT license in the file [LICENSE](LICENSE).

---

# Biblioteca AAC para o overseer

Com esta biblioteca separada, o overseer pode medir streams AAC (AAC-LC, HE-AAC e xHE-AAC). Ela nunca faz parte do arquivo zip do overseer. Você pode obtê-la compilada, em um arquivo zip próprio, na [compilação de teste](https://github.com/reztekado/overseer/releases/tag/test), ou compilá-la a partir do código-fonte na pasta `aac`.

**Antes de usar ou compilar:**

- O decodificador é a Fraunhofer FDK AAC Codec Library for Android. Leia a licença dele, em inglês, no arquivo [NOTICE](NOTICE). Ela não é a licença do overseer.
- Essa licença não dá nenhuma licença de patente. Compile e use a biblioteca somente se você tem a permissão necessária para o seu país e a sua finalidade.
- Não entregue a biblioteca compilada a outras pessoas, sozinha ou junto com o overseer, antes de verificar a licença e as patentes.

**Para usar a biblioteca compilada:** copie o arquivo com final `.dll` ou `.so` para a pasta do programa overseer.

**Para compilar:** coloque a pasta `aac` na pasta do programa overseer e execute um comando. É necessária uma conexão com a internet.

| Sistema | Prepare uma vez | Comando |
|---|---|---|
| Fedora | `sudo dnf install cargo gcc` | `sh aac/build.sh` |
| Windows 10 e 11 | Instale o [rustup](https://rustup.rs). O Visual Studio não é necessário | `aac\build.cmd` |

O comando baixa o código-fonte do decodificador, compila a biblioteca e a coloca ao lado do programa overseer. Para remover o AAC, apague este arquivo:

- Windows: `overseer-aac-windows-x64.dll`
- Fedora em x64: `liboverseer-aac-linux-x64.so`
- Fedora em ARM de 64 bits: `liboverseer-aac-linux-arm64.so`

Os nossos próprios arquivos nesta pasta têm a licença MIT, no arquivo [LICENSE](LICENSE).
