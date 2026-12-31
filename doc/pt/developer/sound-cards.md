<!-- en: b48589ac01cd5639 -->
# Placas de som

O crate `overseer-sound` entrega as amostras de uma placa de som às medições. Ele tem uma única interface para todos os sistemas de som. Por isso, as medições não sabem qual deles está em uso.

## Situação

| Sistema de som | Situação |
|---|---|
| Dispositivo simulado, para testes | Pronto |
| PipeWire no Fedora | Pronto. Testado no Fedora com uma Behringer UMC202HD em 192 kHz por 10 segundos |
| JACK no Fedora | Não iniciado |
| WASAPI e ASIO no Windows | Não iniciado |
| ALSA no Fedora, somente gravação | Não iniciado |

Por enquanto, o crate tem somente entradas. As saídas, para escuta, virão depois.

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

`cargo xtask test-pipewire` testa a conexão com o PipeWire. Ele inicia um serviço PipeWire próprio com um dispositivo virtual. Por isso, não altera o som do computador. Ele compara cada amostra em 48 kHz e 192 kHz, altera o volume, altera a taxa e remove o dispositivo. No Fedora, ele precisa dos pacotes `pipewire`, `pipewire-utils` e `wireplumber`.

Os computadores do GitHub não têm placa de som. Por isso, cada sistema de som real também precisa de um teste feito por uma pessoa com uma placa real. Para esse teste, use o programa de exemplo:

```
cargo run --release --package overseer-sound --example sound-card-test
```

Sem outras palavras, ele mostra os dispositivos. Com o nome de um dispositivo depois de `--`, ele grava o dispositivo e mostra o caminho, as lacunas, o relógio e o nível.
