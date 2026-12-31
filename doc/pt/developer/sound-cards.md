<!-- en: 7457a757677bec7a -->
# Placas de som

O crate `overseer-sound` entrega as amostras de uma placa de som às medições. Ele tem uma única interface para todos os sistemas de som. Por isso, as medições não sabem qual deles está em uso.

## Situação

| Sistema de som | Situação |
|---|---|
| Dispositivo simulado, para testes | Pronto |
| PipeWire no Fedora | Pronto. Testado no Fedora com uma Behringer UMC202HD em 192 kHz por 10 segundos |
| JACK no Fedora | Pronto. Testado com uma placa de som virtual. Não testado com uma placa real |
| WASAPI no Windows, modos exclusivo e compartilhado | Pronto. Testado com o Wine e um dispositivo virtual. Não testado no Windows com uma placa real |
| ASIO no Windows | Pronto. Testado com um driver simulado e, no Wine, com o driver de exemplo da Steinberg. Não testado no Windows com uma placa real |
| ALSA no Fedora, somente gravação | Pronto. Testado com um dispositivo virtual. Não testado com uma placa real |

O PipeWire e o WASAPI também têm uma saída, somente para escuta. Consulte [Escuta](#escuta).

## O caminho das amostras

1. O sistema de som chama o nosso código na thread dele, com os bytes do dispositivo.
2. O `queue::Writer` copia as amostras para uma memória reservada.
3. A medição chama `InputStream::read` na sua própria thread. O resultado é um evento: um bloco, uma lacuna, o fim do stream ou nenhuma amostra durante o limite de tempo.
4. `Block::channel_f32` ou `Block::channel_f64` converte um canal para ponto flutuante.

## Exatidão

- A biblioteca não altera nenhuma amostra. Um bloco contém o número inteiro ou de ponto flutuante que o dispositivo forneceu.
- A conversão para ponto flutuante é exata. Inteiros de até 24 bits podem usar ponto flutuante de 32 bits. Inteiros de 32 bits devem usar ponto flutuante de 64 bits, e `channel_f32` os recusa.
- O fundo de escala é 1,0. O menor inteiro resulta em -1,0, e o maior inteiro fica um passo abaixo de 1,0.
- Os testes comparam cada conversão com uma versão de referência lenta e simples.

Se você tornar a conversão mais rápida, não altere a versão de referência. Os resultados devem continuar iguais, e não apenas próximos.

## Amostras perdidas

Cada bloco tem a posição do seu primeiro quadro (frame). Um quadro contém uma amostra de cada canal. Os quadros perdidos também contam. Por isso, a posição sempre corresponde ao tempo do dispositivo.

| Causa | Tamanho da lacuna |
|---|---|
| O contador do dispositivo salta para a frente | Exato |
| A fila está cheia, porque a medição é lenta demais | Exato |
| O contador do dispositivo volta para trás, ou o sistema informa uma perda sem a quantidade | Desconhecido |

A fila contém 2 segundos de amostras ou mais.

## PipeWire

O `overseer-pipewire-sys` contém um pequeno adaptador em C. Ele usa os cabeçalhos do PipeWire e abre a biblioteca no primeiro uso. Por isso, o programa também inicia em um computador sem o PipeWire. É necessário o PipeWire 1.6 ou mais recente.

O PipeWire sempre entrega ao overseer amostras em ponto flutuante de 32 bits. Elas são exatas para uma placa de até 24 bits.

O PipeWire pode alterar as amostras. O caminho é `Checked` somente se todas estas condições forem verdadeiras, e o overseer as verifica de novo durante a medição:

- A placa e o PipeWire têm a taxa solicitada. O overseer pede essa taxa ao PipeWire, e todos os programas do computador passam a usá-la.
- A placa é o relógio do PipeWire. Caso contrário, o PipeWire adapta a taxa da placa.
- O volume da placa e o do nosso stream são de 100 %, e o mudo está desligado.
- Nenhum outro programa está conectado ao nosso stream.

O PipeWire tem dois valores de volume e não informa qual deles aplica. Por isso, o overseer exige 100 % nos dois. Para uma placa com controle de volume próprio, isso é mais rigoroso que o necessário.

Se a medição for lenta demais, o tamanho de uma lacuna é exato. Se a própria placa perder amostras, o PipeWire apenas estima a quantidade, e o overseer informa o tamanho como desconhecido.

Se outro programa mudar a taxa, o stream termina com `RateChanged`.

## JACK

O crate `jack` abre a biblioteca do JACK no primeiro uso, e o overseer nunca inicia um servidor JACK. Se nenhum servidor estiver em operação, a mensagem de erro informa isso.

Há dois tipos de endereço:

| Endereço | Significado |
|---|---|
| `audio:jack:system:capture_1` | Uma porta de saída. O dispositivo tem um canal |
| `audio:jack:system` | Todas as portas de saída de um programa JACK, na sequência do JACK. `system` é a placa de som |

O servidor define a taxa. Se ela não for a taxa solicitada, o overseer informa um erro.

O caminho é `Direct` somente se todas estas condições forem verdadeiras:

- A biblioteca é a de um servidor JACK real. O PipeWire tem uma biblioteca que a substitui, e ela é a mais comum no Fedora. Ela não informa se o PipeWire altera a taxa ou o nível. O `overseer-jack-sys` lê o texto da versão para identificá-la.
- As amostras vêm da placa de som, e não de outro programa.
- Nenhum outro programa está conectado às nossas portas, porque o JACK soma todos os sinais de uma porta.

O overseer não consegue verificar esta condição. O usuário deve garanti-la:

- O servidor usa a placa de som diretamente, por exemplo com `-d alsa -d hw:1`, e não por meio de uma rede ou de um plug-in do ALSA.

O JACK não altera as amostras entre dois programas. Mas o servidor converte os números inteiros da placa para ponto flutuante, e ele divide por 8.388.607 e não por 8.388.608. Por isso, o nível de uma placa de 24 bits fica 0,000001 dB acima do correto, e o de uma placa de 16 bits fica 0,0003 dB acima. Os valores também são arredondados. Por isso, o programa de teste pode mostrar mais bits usados do que a placa tem. Encontramos isso no código-fonte do JACK 1.9.21. Isso não afeta uma medição, mas as amostras não são idênticas, bit a bit, às da placa. O PipeWire não tem essa diferença.

Se o próprio overseer se atrasar, o tamanho de uma lacuna é exato. Se a placa perder amostras, ou se outro programa for lento demais, o JACK apenas envia uma mensagem. O overseer então informa uma lacuna de tamanho desconhecido. A mensagem chega um pouco depois da perda. Por isso, a posição dessa lacuna é aproximada. O JACK envia a mesma mensagem a todos os programas. Por isso, às vezes as nossas amostras estão completas.

Se uma porta for desconectada, ou se o programa dela parar, o stream termina com `Removed`. Isso também ocorre quando um programa usa o modo "freewheel" do JACK. Se o servidor parar, o stream termina com `Stopped`.

## WASAPI

O crate `wasapi` chama as funções do Windows. Por isso, o overseer não precisa de código `unsafe` aqui. Quem chama seleciona um dos dois modos, e o overseer nunca o altera.

| Assunto | Modo exclusivo | Modo compartilhado |
|---|---|---|
| Caminho | `Direct` | `SystemMixer` |
| Amostras | Os números inteiros do driver, sem o mixer do Windows | Ponto flutuante de 32 bits do mixer do Windows |
| Taxa | A taxa solicitada, se o driver a tiver | A taxa das configurações do Windows. Uma solicitação diferente é um erro |
| Outros programas | Não podem usar o dispositivo | Podem usar o dispositivo |

No modo exclusivo, o overseer seleciona o formato do driver com mais bits. Se o driver coloca 24 bits em 32 bits, o Windows usa a parte alta.

No modo compartilhado, o overseer pede que não haja conversão e, se o dispositivo permitir, que não haja efeitos.

Uma thread do overseer procura novas amostras a cada 10 ms. O Windows guarda as amostras de 200 ms, ou menos, se o driver não tiver tanta memória. O overseer não deixa o Windows acordar a thread, porque alguns dispositivos USB têm problemas com isso.

O Windows informa a posição de cada bloco e um sinal de lacuna. O tamanho de uma lacuna é exato se a posição salta. Se houver somente o sinal, ou se o driver não informar a posição, o tamanho é desconhecido.

Se o dispositivo não estiver mais presente, o stream termina com `Removed`. Se o usuário mudar a taxa nas configurações do Windows no modo compartilhado, ele termina com `RateChanged`.

Duas configurações do Windows podem impedir a gravação, e a mensagem de erro informa quais são: a permissão para o modo exclusivo nas propriedades do dispositivo e o acesso de aplicativos da área de trabalho ao microfone.

A gravação do áudio que outros programas reproduzem (loopback) ainda não existe.

## ASIO

ASIO é uma marca registrada da Steinberg Media Technologies GmbH.

O `overseer-asio-sys` contém um pequeno adaptador em C++ e três arquivos de interface do SDK da Steinberg. Consulte `native/asio.md` para ver a licença. O driver vem do fabricante da placa de som. O overseer encontra os drivers no registro do Windows.

- O endereço contém o nome do driver, por exemplo `audio:asio:Nome do driver`. Um dispositivo é um driver, com todas as suas entradas.
- O caminho é sempre `Direct`, porque o Windows não está nele. Alguns drivers têm um mixer ou um controle de nível no próprio painel. O overseer não consegue vê-lo. Por isso, o usuário deve ajustá-lo para a entrada direta.
- O overseer seleciona a taxa e a lê de volta. Uma taxa que o driver não tem é um erro.
- O driver seleciona o formato das amostras. O overseer lê inteiros de 16, 24 e 32 bits, também 24 bits na parte baixa de 32 bits, e ponto flutuante de 32 bits.
- Muitos drivers colocam 24 bits em 32 bits, e o ASIO não informa isso. Nesse caso, o número de bits da placa não é conhecido.
- O overseer usa o tamanho de bloco que o driver prefere.

Os drivers ASIO não sabem qual programa os chama. Por isso, somente um driver pode estar aberto em um processo. Um segundo driver causa um erro. Muitos drivers também permitem somente um programa por vez, e o overseer mostra a mensagem do driver.

Para mostrar os dispositivos, o overseer precisa abrir cada driver por um curto tempo. Se um driver não abre, a lista mostra o motivo.

Uma thread do driver entrega as amostras, e o adaptador as copia. Outra thread, do overseer, abre o driver e atende aos pedidos dele:

| Mensagem do driver | O que o overseer faz |
|---|---|
| A posição salta | Informa uma lacuna com o tamanho exato |
| Sobrecarga, mas a posição não salta | Informa uma lacuna com tamanho desconhecido |
| Reset ou resync, por exemplo depois de uma alteração no painel | Abre o driver novamente e informa uma lacuna com tamanho desconhecido |
| O driver não abre novamente | Termina o stream com `Removed` |
| Uma taxa diferente | Termina o stream com `RateChanged` |
| Sem relógio | Termina o stream com `Failed(-995)` |

Se um driver para sem uma mensagem, o overseer não recebe mais amostras, e `InputStream::read` retorna `Timeout`.

## ALSA

O ALSA é para um computador sem servidor de som, por exemplo um Raspberry Pi sem ambiente gráfico. Esta conexão é pequena, e as funções novas vão para a conexão com o PipeWire.

O `overseer-alsa-sys` contém as funções do ALSA de que o overseer precisa. Ele abre a biblioteca no primeiro uso. Por isso, o programa também inicia em um computador sem o ALSA.

- O endereço contém o nome da placa e o número do dispositivo, por exemplo `audio:alsa:CODEC,0`.
- O overseer usa somente o dispositivo direto `hw:`, que não tem conversões. O caminho é sempre `Direct`.
- O overseer seleciona o formato do dispositivo com mais bits. Muitas placas têm 24 bits, e o driver os coloca na parte alta de 32 bits. Nesse caso, o overseer entrega os 24 bits.
- Se o dispositivo não tem a taxa solicitada, o overseer apresenta um erro.
- Se outro programa usa o dispositivo, o overseer apresenta um erro. O PipeWire fecha uma placa cerca de 5 segundos depois do último uso.
- O controle de nível da placa pode alterar o nível, mesmo neste caminho. O overseer não lê nem altera esse controle.

Uma thread do overseer procura novas amostras a cada 10 ms. O driver guarda as amostras de cerca de 200 ms. Se a thread atrasa mais do que isso, amostras são perdidas. O ALSA não informa a quantidade. Por isso, o tamanho da lacuna não é conhecido.

Se a placa não está mais presente, o stream termina com `Removed`.

## Escuta

O trait `SoundOutput` abre um dispositivo de saída ou o dispositivo padrão do usuário. A saída tem 1 ou 2 canais. O som passa pelo mixer do computador, que converte a taxa se necessário.

**Não use a saída para uma medição.** As amostras não são exatas, por estes motivos:

- Os relógios da fonte e da saída são diferentes. O overseer mantém 0,2 segundo de som em reserva. Se a reserva fica grande ou pequena demais, o overseer torna alguns blocos da saída um quadro mais curtos ou mais longos.
- As amostras acima do fundo de escala são limitadas, e um valor que não é um número vira silêncio.

`OutputStream::write` nunca espera. Se a saída é lenta demais, o overseer descarta som e informa o número de quadros descartados. Por isso, a escuta não atrasa uma medição. Se a fonte é lenta demais, a saída fica em silêncio até a reserva estar cheia novamente.

Se o usuário remove o dispositivo, o PipeWire seleciona outro. No Windows, a saída termina, e `OutputStream::is_ended` informa isso.

Um driver de som com defeito não pode parar uma medição. Por isso, o programa principal deve abrir a saída em um processo próprio.

## Regras para a thread do sistema de som

Esta thread tem um limite de tempo rigoroso. Nela, não:

- reserve nem libere memória
- espere nem use um lock
- abra, leia ou grave um arquivo, nem escreva no log
- acorde outra thread.

O `queue::Writer` segue estas regras. O leitor procura novas amostras a cada 5 ms.

## Adicione um sistema de som

1. Crie um tipo com o trait `SoundSystem`.
2. Em `open_input`, recuse uma configuração que o dispositivo não tem. Nunca selecione outra taxa ou outro dispositivo.
3. Crie uma fila com `queue::queue`. Entregue o `Writer` à thread do sistema de som e o `Reader` a `InputStream::new`.
4. Informe a posição do dispositivo a `Writer::write`. Se o sistema não tem uma posição, use `Writer::lost` para informar uma perda.
5. Defina `PathState` corretamente. Use `Direct` ou `Checked` somente se nada puder alterar as amostras.
6. Chame `Writer::end` com o motivo quando o dispositivo parar.
7. Coloque código `unsafe` somente em um crate com nome terminado em `-sys`.

## Testes

`cargo test --package overseer-sound` faz os testes. Eles não precisam de uma placa de som, porque o dispositivo simulado fornece amostras com valores conhecidos. Ele também pode perder amostras, parar, mudar a taxa ou estar ocupado.

`cargo xtask test-pipewire` testa a conexão com o PipeWire. Ele inicia um serviço PipeWire próprio com um dispositivo virtual. Por isso, não altera o som do computador. Ele compara cada amostra em 48 kHz e 192 kHz, altera o volume, altera a taxa e remove o dispositivo. Ele também reproduz amostras conhecidas em uma saída virtual e as compara. No Fedora, ele precisa dos pacotes `pipewire`, `pipewire-utils` e `wireplumber`.

`cargo xtask test-jack` testa a conexão com o JACK da mesma maneira. Ele inicia um servidor JACK com uma placa de som virtual em 48 kHz e 192 kHz e, depois, a interface JACK do PipeWire. Um programa do teste fornece amostras conhecidas, e também causa perdas e altera as conexões. No Fedora, ele também precisa dos pacotes `jack-audio-connection-kit` e `pipewire-jack-audio-connection-kit-libs`.

`cargo xtask test-alsa` testa a conexão com o ALSA. A biblioteca do ALSA lê um arquivo com amostras conhecidas, e o teste compara cada uma delas em 48 kHz e 192 kHz, em quatro formatos. Esse dispositivo virtual não pode perder amostras nem ser removido. Por isso, uma placa simulada nos testes comuns faz isso. A lista das placas também precisa de uma placa real. No Fedora, o teste precisa do pacote `alsa-lib`.

`tests/asio.rs` testa a conexão com o ASIO no Windows, com um driver simulado no crate `overseer-asio-sys`. Ele compara cada amostra em cinco formatos e causa perdas, um reset, uma remoção e uma mudança de taxa. O driver simulado altera o registro somente para o programa de teste. Ele não usa a função do Windows que abre um driver. Testamos essa função no Wine, com o driver de exemplo do SDK da Steinberg.

Não há um teste automático do WASAPI com amostras, porque o GitHub só tem computadores Windows sem dispositivo de som. Lá, os testes apenas confirmam que as funções do Windows respondem. Para testar as amostras sem o Windows, usamos a versão para Windows do teste no Wine, com um dispositivo virtual do PulseAudio. Da mesma maneira, reproduzimos um tom e não encontramos nenhuma lacuna nele. O Wine não é o Windows. Por isso, isso não substitui um teste no Windows 10 e no Windows 11.

Os computadores do GitHub não têm placa de som. Por isso, cada sistema de som real também precisa de um teste feito por uma pessoa com uma placa real. Para esse teste, use o programa de exemplo:

```
cargo run --release --package overseer-sound --example sound-card-test
```

Sem outras palavras, ele mostra os dispositivos. Com o número ou o endereço de um dispositivo depois de `--`, ele grava o dispositivo e mostra o caminho, as lacunas, o relógio e o nível. Com `tone`, ele reproduz um tom baixo.
