<!-- en: 71e34b823ef721ee -->
# Programas de teste

O GitHub gera estes arquivos depois de cada alteração do overseer. Eles são só para testes e não são uma versão final. Baixe-os do [lançamento "Test build"](https://github.com/reztekado/overseer/releases/tag/test). O arquivo `SHA256SUMS.txt` contém as somas de verificação deles.

| Sistema | Programas | Biblioteca AAC (opcional) |
|---|---|---|
| Windows 10 e 11, x86_64 | `overseer-test-windows-x64.zip` | `overseer-aac-windows-x64.zip` |
| Fedora 44 e 45, x86_64 | `overseer-test-linux-x64.zip` | `overseer-aac-linux-x64.zip` |
| Fedora 44 e 45 em um Raspberry Pi, aarch64 | `overseer-test-linux-arm64.zip` | `overseer-aac-linux-arm64.zip` |

## Inicie um programa

1. Extraia o arquivo zip com os programas.
2. Abra um terminal na pasta com os programas.
3. Digite o nome do programa. No Fedora, escreva `./` antes dele, por exemplo `./stream-test`. No Windows, escreva `.\` antes dele.

Os programas não têm assinatura digital. Por isso, o Windows pode mostrar um aviso na primeira vez.

| Programa | Tarefa | Exemplo dos parâmetros |
|---|---|---|
| `overseer` | O próprio programa. Veja [Usar o programa](https://github.com/reztekado/overseer/blob/main/doc/pt/user/program.md) | `measure sim:tone --time 30s` |
| `stream-test` | Lê uma emissora Icecast, Shoutcast ou HLS e mostra os dados e o loudness dela | `<endereço> --time 60` |
| `fm-tuner` | Mede uma emissora de FM com um RTL-SDR: modulação, RDS e reflexões | `104.5` |
| `rtlsdr_test` | Verifica se o RTL-SDR funciona corretamente | `104.5` |
| `sound-card-test` | Mostra as placas de som e testa uma entrada ou uma saída | Sem parâmetro |
| `measure-wav` | Mede o loudness, o punch e a fala de um arquivo WAV | `arquivo.wav speech.safetensors` |
| `stream-file` | Decodifica um arquivo como se uma emissora o transmitisse: MP3, FLAC, ou Ogg com FLAC ou Opus | `arquivo.ogg` |
| `mp3-test` | Decodifica um arquivo MP3 | `arquivo.mp3` |
| `aac-test` | Testa a biblioteca AAC | Sem parâmetro |

No Windows, o RTL-SDR precisa do driver USB WinUSB, que você instala com a ferramenta Zadig.

## Adicione a biblioteca AAC

Os programas não contêm um decodificador AAC. Para medir streams AAC:

1. Extraia o arquivo zip da biblioteca AAC. Leia `AAC-NOTICE.txt`. Ele contém, em inglês, a licença do decodificador, que é diferente da licença do overseer e não dá nenhuma licença de patente.
2. Copie o arquivo da biblioteca para a pasta com os programas: o arquivo com final `.dll` no Windows, ou `.so` no Fedora.
3. Inicie `aac-test`. A última linha deve ser `RESULT: PASS`.
4. Para o `stream-test`, informe também o arquivo: `<endereço> --aac <arquivo da biblioteca>`.

## Licenças

O arquivo `LICENSE.txt` contém a licença do overseer (AGPL-3.0-only). A pasta `licenses` contém as licenças das partes de outras pessoas. `SOURCE.txt` mostra onde obter o código-fonte exato.

ASIO é uma marca registrada da Steinberg Media Technologies GmbH.
